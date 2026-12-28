use std::{
    fs,
    path::PathBuf,
    sync::{Arc, RwLock},
    time::SystemTime,
};

use axum::{
    Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::Response,
    routing::get,
};
use chrono::Utc;

use crate::catalog::{
    adapters::outbound::{
        pg_repository::PgCatalogRepository, pg_stand_repository::PgStandRepository,
    },
    application::{CatalogService, stand_service::StandService},
    domain::{money::Money, stand::StandStatus},
};
use crate::inventory::adapters::outbound::pg_repository::PgInventoryRepository;

const DEFAULT_STOREFRONT_SHELL: &str = r#"<!doctype html><html lang="pt-BR"><head><meta charset="utf-8"><title>Ibaretama</title><base href="/"></head><body><app-root></app-root></body></html>"#;

#[derive(Debug, Default)]
struct CachedShell {
    modified: Option<SystemTime>,
    len: u64,
    html: Option<String>,
}

/// Runtime loader for Angular's `index.html` shell (ADR-028 / C15).
/// Hot-reloads automatically whenever `STOREFRONT_INDEX_PATH` changes (e.g., independent
/// frontend deploys or rollbacks) and keeps the last valid shell on transient/corrupt reads.
#[derive(Debug, Clone)]
pub struct StorefrontShellLoader {
    path: Option<PathBuf>,
    cache: Arc<RwLock<CachedShell>>,
}

impl StorefrontShellLoader {
    pub fn from_env() -> Self {
        let path = std::env::var_os("STOREFRONT_INDEX_PATH")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        Self::from_path(path)
    }

    pub fn from_path(path: Option<PathBuf>) -> Self {
        Self {
            path,
            cache: Arc::new(RwLock::new(CachedShell::default())),
        }
    }

    pub fn current_html(&self) -> String {
        let Some(path) = &self.path else {
            return DEFAULT_STOREFRONT_SHELL.to_string();
        };

        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "storefront index shell unavailable; keeping cached/fallback HTML"
                );
                return self
                    .cache
                    .read()
                    .ok()
                    .and_then(|g| g.html.clone())
                    .unwrap_or_else(|| DEFAULT_STOREFRONT_SHELL.to_string());
            }
        };

        let modified = meta.modified().ok();
        let len = meta.len();

        if let Ok(guard) = self.cache.read()
            && guard.modified == modified
            && guard.len == len
            && let Some(html) = &guard.html
        {
            return html.clone();
        }

        match fs::read_to_string(path) {
            Ok(html) if is_valid_angular_shell(&html) => {
                if let Ok(mut guard) = self.cache.write() {
                    guard.modified = modified;
                    guard.len = len;
                    guard.html = Some(html.clone());
                }
                html
            }
            Ok(_) => {
                tracing::error!(
                    path = %path.display(),
                    "ignoring invalid storefront index shell missing Angular bootstrap markers"
                );
                self.cache
                    .read()
                    .ok()
                    .and_then(|g| g.html.clone())
                    .unwrap_or_else(|| DEFAULT_STOREFRONT_SHELL.to_string())
            }
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "failed to read storefront index shell; keeping cached/fallback HTML"
                );
                self.cache
                    .read()
                    .ok()
                    .and_then(|g| g.html.clone())
                    .unwrap_or_else(|| DEFAULT_STOREFRONT_SHELL.to_string())
            }
        }
    }
}

fn is_valid_angular_shell(html: &str) -> bool {
    html.contains("<app-root>") && html.contains("<script") && html.contains("</head>")
}

#[derive(Clone)]
pub struct OpenGraphState {
    pub catalog_service: CatalogService<PgCatalogRepository>,
    pub stand_service: StandService<PgStandRepository, PgInventoryRepository>,
    pub public_base_url: String,
    pub shell_loader: StorefrontShellLoader,
}

pub fn open_graph_routes(state: OpenGraphState) -> Router {
    Router::new()
        .route("/stands/{slug}", get(render_stand_og_page))
        .route("/produtos/{slug}", get(render_product_og_page))
        .with_state(state)
}

struct OgMetadata {
    title: String,
    description: String,
    og_type: &'static str,
    canonical_url: String,
    image_url: Option<String>,
}

pub async fn render_stand_og_page(
    State(state): State<OpenGraphState>,
    Path(slug): Path<String>,
) -> Response {
    let stand = match state.stand_service.find_public_stand_by_slug(&slug).await {
        Ok(Some(s)) => s,
        Ok(None) => return not_found_html_response(&state),
        Err(err) => {
            tracing::error!(error = %err, "failed to load stand for Open Graph rendering");
            return not_found_html_response(&state);
        }
    };

    let status_prefix = match stand.status {
        StandStatus::Published => "",
        StandStatus::Suspended => "[Stand suspenso] ",
        StandStatus::Closed => "[Stand encerrado] ",
        StandStatus::Draft => return not_found_html_response(&state),
    };

    let raw_desc = if stand.description.trim().is_empty() {
        format!("{status_prefix}Suculentas enviadas exclusivamente em raiz nua na loja Ibaretama.")
    } else {
        format!("{status_prefix}{}", stand.description.trim())
    };

    let canonical_url = format!("{}/stands/{}", state.public_base_url, stand.slug.as_str());
    let image_url = stand
        .cover_storage_key
        .map(|k| format!("{}/media/images/{k}/800.webp", state.public_base_url));

    let meta = OgMetadata {
        title: format!("{} — Ibaretama", stand.title.trim()),
        description: truncate_chars(&raw_desc, 200),
        og_type: "website",
        canonical_url,
        image_url,
    };

    html_response(
        StatusCode::OK,
        &render_og_in_shell(&state.shell_loader.current_html(), &meta),
        true,
    )
}

pub async fn render_product_og_page(
    State(state): State<OpenGraphState>,
    Path(slug): Path<String>,
) -> Response {
    let product = match state
        .catalog_service
        .find_active_product_by_slug(&slug)
        .await
    {
        Ok(Some(p)) => p,
        Ok(None) => return not_found_html_response(&state),
        Err(err) => {
            tracing::error!(error = %err, "failed to load product for Open Graph rendering");
            return not_found_html_response(&state);
        }
    };

    let now = Utc::now();
    let price_brl = product
        .price
        .effective_price(now)
        .or(product.price.regular)
        .map(Money::to_brl_string)
        .map(|s| s.replace('.', ","));

    let mut desc_parts = Vec::new();
    if let Some(price) = price_brl {
        desc_parts.push(format!("R$ {price}"));
    }
    desc_parts.push("Envio em raiz nua.".to_string());
    if !product.description.trim().is_empty() {
        desc_parts.push(product.description.trim().to_string());
    }
    let raw_desc = desc_parts.join(" — ");

    let primary_image = product
        .images
        .iter()
        .find(|img| img.is_primary)
        .or_else(|| product.images.first());
    let image_url = primary_image.map(|img| {
        format!(
            "{}/media/images/{}/800.webp",
            state.public_base_url, img.storage_key
        )
    });

    let canonical_url = format!(
        "{}/produtos/{}",
        state.public_base_url,
        product.slug.as_str()
    );

    let meta = OgMetadata {
        title: format!("{} — Ibaretama", product.commercial_name.trim()),
        description: truncate_chars(&raw_desc, 200),
        og_type: "product",
        canonical_url,
        image_url,
    };

    html_response(
        StatusCode::OK,
        &render_og_in_shell(&state.shell_loader.current_html(), &meta),
        true,
    )
}

fn not_found_html_response(state: &OpenGraphState) -> Response {
    let meta = OgMetadata {
        title: "Página não encontrada — Ibaretama".to_string(),
        description: "Suculentas cultivadas com cuidado e enviadas exclusivamente em raiz nua."
            .to_string(),
        og_type: "website",
        canonical_url: state.public_base_url.clone(),
        image_url: None,
    };
    html_response(
        StatusCode::NOT_FOUND,
        &render_og_in_shell(&state.shell_loader.current_html(), &meta),
        false,
    )
}

fn html_response(status: StatusCode, body: &str, cacheable: bool) -> Response {
    let cache_control = if cacheable {
        "public, max-age=60"
    } else {
        "no-store"
    };

    Response::builder()
        .status(status)
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        )
        .header(
            header::CACHE_CONTROL,
            HeaderValue::from_static(cache_control),
        )
        .header(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        )
        .body(Body::from(body.to_string()))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

fn render_og_in_shell(index: &str, meta: &OgMetadata) -> String {
    let title = escape_html(&meta.title);
    let desc = escape_html(&meta.description);
    let url = escape_html(&meta.canonical_url);
    let og_type = escape_html(meta.og_type);

    let image_tags = match &meta.image_url {
        Some(img) => {
            let escaped = escape_html(img);
            format!(
                "\n  <meta property=\"og:image\" content=\"{escaped}\">\n  <meta name=\"twitter:card\" content=\"summary_large_image\">"
            )
        }
        None => "\n  <meta name=\"twitter:card\" content=\"summary\">".to_string(),
    };

    let tags = format!(
        r#"<title>{title}</title>
  <meta name="description" content="{desc}">
  <link rel="canonical" href="{url}">
  <meta property="og:site_name" content="Ibaretama">
  <meta property="og:locale" content="pt_BR">
  <meta property="og:type" content="{og_type}">
  <meta property="og:title" content="{title}">
  <meta property="og:description" content="{desc}">
  <meta property="og:url" content="{url}">{image_tags}
"#
    );

    let (head, body) = index.split_once("</head>").unwrap_or((index, ""));
    let mut head = head.to_owned();
    remove_element(&mut head, "<title>", "</title>");
    remove_element(&mut head, r#"<meta name="description""#, ">");
    format!("{head}{tags}</head>{body}")
}

fn remove_element(head: &mut String, start_tag: &str, end_tag: &str) {
    if let Some(start) = head.find(start_tag)
        && let Some(end) = head[start..].find(end_tag)
    {
        head.replace_range(start..start + end + end_tag.len(), "");
    }
}

/// Deterministic HTML & attribute escaping preventing XSS injection (ADR-028).
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    let mut chars = input.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

#[cfg(test)]
mod tests {
    use super::escape_html;

    #[test]
    fn escapes_all_html_and_attribute_special_characters() {
        let payload = r#""'><script>alert('xss' & "1")</script>"#;
        let escaped = escape_html(payload);
        assert!(!escaped.contains('<'));
        assert!(!escaped.contains('>'));
        assert!(!escaped.contains('"'));
        assert!(!escaped.contains('\''));
        assert!(escaped.contains("&lt;script&gt;"));
        assert!(escaped.contains("&quot;"));
        assert!(escaped.contains("&#x27;"));
        assert!(escaped.contains("&amp;"));
    }
}

#[cfg(test)]
mod shell_tests {
    use super::*;

    #[test]
    fn open_graph_preserves_angular_bootstrap_assets() {
        let index = r#"<html><head><title>Loja</title><meta name="description" content="Loja"><link rel="stylesheet" href="styles-HASH.css"></head><body><app-root></app-root><script src="main-HASH.js" type="module"></script></body></html>"#;
        let html = render_og_in_shell(
            index,
            &OgMetadata {
                title: "Produto & loja".into(),
                description: "Suculenta".into(),
                og_type: "product",
                canonical_url: "https://example.test/produtos/lola".into(),
                image_url: None,
            },
        );
        assert!(html.contains("<title>Produto &amp; loja</title>"));
        assert!(html.contains(r#"href="styles-HASH.css""#));
        assert!(html.contains(r#"src="main-HASH.js""#));
        assert_eq!(html.matches(r#"name="description""#).count(), 1);
    }

    #[test]
    fn shell_loader_reloads_on_change_and_rejects_corrupt_replacement() {
        let dir =
            std::env::temp_dir().join(format!("ibaretama-shell-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("index.html");

        let v1 = r#"<!doctype html><html><head><title>V1</title><link rel="stylesheet" href="styles-V1.css"></head><body><app-root></app-root><script src="main-V1.js" type="module"></script></body></html>"#;
        fs::write(&file, v1).unwrap();

        let loader = StorefrontShellLoader::from_path(Some(file.clone()));
        assert!(loader.current_html().contains("main-V1.js"));

        // Corrupt file must NOT replace last valid cached shell.
        fs::write(&file, "<html>broken</html>").unwrap();
        assert!(loader.current_html().contains("main-V1.js"));

        // Valid updated release shell hot-reloads automatically.
        let v2 = r#"<!doctype html><html><head><title>V2</title><link rel="stylesheet" href="styles-V222.css"></head><body><app-root></app-root><script src="main-V222.js" type="module"></script></body></html>"#;
        fs::write(&file, v2).unwrap();
        assert!(loader.current_html().contains("main-V222.js"));
        assert!(loader.current_html().contains("styles-V222.css"));

        let _ = fs::remove_dir_all(&dir);
    }
}
