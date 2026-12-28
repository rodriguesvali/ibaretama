import http from 'k6/http';
import { check, sleep } from 'k6';
import { Rate, Trend } from 'k6/metrics';
import exec from 'k6/execution';

const catalogReadDuration = new Trend('catalog_read_duration', true);
const cartMutationDuration = new Trend('cart_mutation_duration', true);
const rateLimited = new Rate('rate_limited');

const baseUrl = __ENV.BASE_URL || 'http://localhost:8080';
const sessions = JSON.parse(__ENV.K6_CART_SESSIONS || '[]');
const cartVus = 10;

const mode = __ENV.K6_FLOW || 'catalog';

export const options = {
  scenarios:
    mode === 'cart'
      ? {
          cart: {
            executor: 'constant-vus',
            vus: cartVus,
            duration: '30s',
            exec: 'cartPeakFlow',
          },
        }
      : mode === 'mixed'
        ? {
            browsing: {
              executor: 'ramping-vus',
              startVUs: 5,
              stages: [
                { duration: '20s', target: 25 },
                { duration: '40s', target: 50 },
                { duration: '20s', target: 0 },
              ],
              exec: 'browsingFlow',
            },
            cart_peak: {
              executor: 'constant-vus',
              vus: cartVus,
              duration: '40s',
              startTime: '20s',
              exec: 'cartPeakFlow',
            },
          }
        : {
            catalog: {
              executor: 'ramping-vus',
              startVUs: 5,
              stages: [
                { duration: '20s', target: 25 },
                { duration: '40s', target: 50 },
                { duration: '20s', target: 0 },
              ],
              exec: 'browsingFlow',
            },
          },
  thresholds: {
    http_req_failed: ['rate<0.02'],
    checks: ['rate>0.98'],
    rate_limited: ['rate<0.02'],
    ...(mode === 'cart'
      ? { cart_mutation_duration: ['p(95)<800'] }
      : mode === 'mixed'
        ? {
            catalog_read_duration: ['p(95)<500'],
            cart_mutation_duration: ['p(95)<800'],
          }
        : { catalog_read_duration: ['p(95)<500'] }),
  },
};

export function setup() {
  if (mode !== 'catalog' && mode !== 'cart' && mode !== 'mixed') {
    throw new Error('K6_FLOW aceita catalog, cart ou mixed.');
  }
  if (mode === 'catalog') return;
  if (
    !__ENV.K6_PRODUCT_ID ||
    sessions.length !== cartVus ||
    sessions.some((session) => !session.cookie || !session.csrfToken)
  ) {
    throw new Error('Configure K6_PRODUCT_ID e K6_CART_SESSIONS com dez sessões de teste.');
  }
}

function measure(response, metric) {
  const ok = response.status >= 200 && response.status < 300;
  const isRateLimited = response.status === 429;
  rateLimited.add(isRateLimited);
  // Include slow non-429 responses (e.g., 5xx timeouts) so p(95) is never masked by error filtering.
  if (!isRateLimited) metric.add(response.timings.duration);
  return check(response, { 'resposta bem-sucedida': () => ok });
}

export function browsingFlow() {
  const params = { tags: { kind: 'catalog_read' } };
  measure(http.get(`${baseUrl}/api/v1/stands`, params), catalogReadDuration);
  measure(http.get(`${baseUrl}/api/v1/products?page_size=24`, params), catalogReadDuration);
  // Stay comfortably under the 60 req/min/IP read limit when multiple VUs share a local load generator IP.
  sleep(3);
}

export function cartPeakFlow() {
  // Each VU owns a separate test account and cart.
  const idx = (exec.vu.idInScenario - 1) % sessions.length;
  const session = sessions[idx];
  const params = {
    headers: {
      'Content-Type': 'application/json',
      Cookie: session.cookie,
      Origin: __ENV.K6_ORIGIN || baseUrl,
      'X-CSRF-Token': session.csrfToken,
    },
    tags: { kind: 'cart_mutation' },
  };
  const url = `${baseUrl}/api/v1/cart/items`;
  const response = http.post(
    url,
    JSON.stringify({ product_id: __ENV.K6_PRODUCT_ID, quantity: 1 }),
    params,
  );
  if (measure(response, cartMutationDuration)) {
    measure(http.del(`${url}/${__ENV.K6_PRODUCT_ID}`, null, params), cartMutationDuration);
  }
  // 2 writes every 5 seconds leaves room under the per-account limit.
  sleep(5);
}
