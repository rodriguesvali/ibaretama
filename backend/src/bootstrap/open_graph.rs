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

#[derive(Clone)]
pub struct OpenGraphState {
    pub catalog_service: CatalogService<PgCatalogRepository>,
    pub stand_service: StandService<PgStandRepository, PgInventoryRepository>,
    pub public_base_url: String,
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
        Ok(None) => return not_found_html_response(&state.public_base_url),
        Err(err) => {
            tracing::error!(error = %err, "failed to load stand for Open Graph rendering");
            return not_found_html_response(&state.public_base_url);
        }
    };

    let status_prefix = match stand.status {
        StandStatus::Published => "",
        StandStatus::Suspended => "[Stand suspenso] ",
        StandStatus::Closed => "[Stand encerrado] ",
        StandStatus::Draft => return not_found_html_response(&state.public_base_url),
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

    html_response(StatusCode::OK, &render_og_html(&meta), true)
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
        Ok(None) => return not_found_html_response(&state.public_base_url),
        Err(err) => {
            tracing::error!(error = %err, "failed to load product for Open Graph rendering");
            return not_found_html_response(&state.public_base_url);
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

    html_response(StatusCode::OK, &render_og_html(&meta), true)
}

fn not_found_html_response(public_base_url: &str) -> Response {
    let meta = OgMetadata {
        title: "Página não encontrada — Ibaretama".to_string(),
        description: "Suculentas cultivadas com cuidado e enviadas exclusivamente em raiz nua."
            .to_string(),
        og_type: "website",
        canonical_url: public_base_url.to_string(),
        image_url: None,
    };
    html_response(StatusCode::NOT_FOUND, &render_og_html(&meta), false)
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

fn render_og_html(meta: &OgMetadata) -> String {
    const INDEX: &str = include_str!(concat!(env!("OUT_DIR"), "/storefront-index.html"));
    render_og_in_shell(INDEX, meta)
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

    let (head, body) = index.split_once("</head>").expect("valid Angular index");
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
}
