use utoipa::OpenApi;

use crate::bootstrap::{self, HealthResponse};
use crate::shared::problem::ProblemDetails;

#[derive(OpenApi)]
#[openapi(
    version = "3.1.0",
    info(
        title = "Ibaretama API",
        description = "API REST v1 do e-commerce de loja única Ibaretama.",
        version = "0.1.0"
    ),
    paths(
        bootstrap::health_live,
        bootstrap::health_ready,
    ),
    components(
        schemas(
            HealthResponse,
            ProblemDetails,
        )
    ),
    tags(
        (name = "health", description = "Verificações de vitalidade e prontidão")
    )
)]
pub struct ApiDoc;
