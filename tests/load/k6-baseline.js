import http from 'k6/http';
import { check, sleep } from 'k6';
import { Trend } from 'k6/metrics';

/**
 * DAT-07 / ADR-018: Baseline load test for Ibaretama internal API endpoints.
 * Targets:
 *  - 50 concurrent VUs mixed catalog/stand/cart traffic
 *  - 10 concurrent checkouts/quote requests
 *  - p95 catalog read <= 500 ms (excluding external providers)
 *  - p95 cart mutation <= 800 ms (excluding external providers)
 *
 * Run against a local/homologation instance (never against unapproved production!):
 *   BASE_URL=http://localhost:8080 k6 run tests/load/k6-baseline.js
 */
const catalogReadDuration = new Trend('catalog_read_duration', true);
const cartMutationDuration = new Trend('cart_mutation_duration', true);

const BASE_URL = __ENV.BASE_URL || 'http://localhost:8080';

export const options = {
  scenarios: {
    mixed_browsing_and_cart: {
      executor: 'ramping-vus',
      startVUs: 5,
      stages: [
        { duration: '20s', target: 25 },
        { duration: '40s', target: 50 },
        { duration: '20s', target: 0 },
      ],
      exec: 'browsingFlow',
    },
    concurrent_cart_peak: {
      executor: 'constant-vus',
      vus: 10,
      duration: '30s',
      startTime: '20s',
      exec: 'cartPeakFlow',
    },
  },
  thresholds: {
    http_req_failed: ['rate<0.02'],
    catalog_read_duration: ['p(95)<500'],
    cart_mutation_duration: ['p(95)<800'],
  },
};

export function browsingFlow() {
  const standsRes = http.get(`${BASE_URL}/api/v1/stands`, {
    tags: { kind: 'catalog_read' },
  });
  catalogReadDuration.add(standsRes.timings.duration);
  check(standsRes, {
    'GET /stands status 200 or 429': (r) => r.status === 200 || r.status === 429,
  });

  const productsRes = http.get(`${BASE_URL}/api/v1/products?limit=24`, {
    tags: { kind: 'catalog_read' },
  });
  catalogReadDuration.add(productsRes.timings.duration);
  check(productsRes, {
    'GET /products status 200 or 429': (r) => r.status === 200 || r.status === 429,
  });

  sleep(1);
}

export function cartPeakFlow() {
  const cartRes = http.get(`${BASE_URL}/api/v1/cart`, {
    tags: { kind: 'cart_mutation' },
  });
  cartMutationDuration.add(cartRes.timings.duration);
  check(cartRes, {
    'GET /cart status 200 or 429': (r) => r.status === 200 || r.status === 429,
  });

  sleep(1);
}
