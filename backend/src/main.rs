//! fambank backend binary: wires the Postgres repositories, the argon2
//! password hasher, the HS256 JWT issuer and the system clock into the auth,
//! transaction, category and metrics services, then serves the HTTP
//! adapter.
//!
//! Configuration via environment variables:
//! - `DATABASE_URL` (required) - Postgres connection string,
//! - `JWT_SECRET` (required for stable tokens; when unset a random ephemeral
//!   secret is generated, which invalidates all tokens on restart),
//! - `BIND` (optional, default `0.0.0.0:8080`) - listen address.

use std::sync::Arc;

use fambank_backend::adapters::clock::SystemClock;
use fambank_backend::adapters::http::app_router;
use fambank_backend::adapters::jwt::Hs256TokenIssuer;
use fambank_backend::adapters::password::Argon2PasswordHasher;
use fambank_backend::adapters::postgres::{
    run_migrations, PgCategoryRepository, PgMetricsRepository, PgTransactionRepository,
    PgUserRepository,
};
use fambank_backend::application::auth_service::AuthService;
use fambank_backend::application::category_service::CategoryService;
use fambank_backend::application::metrics_service::MetricsService;
use fambank_backend::application::transaction_service::TransactionService;
use fambank_backend::ports::{
    Clock, PasswordHasher, TokenIssuer, TransactionRepository, UserRepository,
};
use sqlx::postgres::PgPoolOptions;
use tower_http::cors::{Any, CorsLayer};
use uuid::Uuid;

#[tokio::main]
async fn main() {
    let database_url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set to a Postgres connection string");
    let jwt_secret = std::env::var("JWT_SECRET").unwrap_or_else(|_| {
        let ephemeral = format!("{}{}", Uuid::new_v4(), Uuid::new_v4());
        eprintln!(
            "WARNING: JWT_SECRET is not set; using an ephemeral random secret. \
                   All issued tokens become invalid on restart."
        );
        ephemeral
    });
    let bind = std::env::var("BIND").unwrap_or_else(|_| "0.0.0.0:8080".to_string());

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await
        .expect("must connect to Postgres at DATABASE_URL");
    run_migrations(&pool)
        .await
        .expect("migrations must apply cleanly");

    let users: Arc<dyn UserRepository> = Arc::new(PgUserRepository::new(pool.clone()));
    let transactions: Arc<dyn TransactionRepository> =
        Arc::new(PgTransactionRepository::new(pool.clone()));
    let categories = Arc::new(PgCategoryRepository::new(pool.clone()));
    let metrics = Arc::new(PgMetricsRepository::new(pool));
    let hasher: Arc<dyn PasswordHasher> = Arc::new(Argon2PasswordHasher::new());
    let tokens: Arc<dyn TokenIssuer> = Arc::new(Hs256TokenIssuer::new(jwt_secret));
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);

    let auth = Arc::new(AuthService::new(
        users,
        hasher,
        tokens.clone(),
        clock.clone(),
    ));
    let transaction_service = Arc::new(TransactionService::new(
        transactions,
        categories.clone(),
        tokens.clone(),
        clock.clone(),
    ));
    let category_service = Arc::new(CategoryService::new(
        categories.clone(),
        tokens.clone(),
        clock.clone(),
    ));
    let metrics_service = Arc::new(MetricsService::new(metrics, categories, tokens, clock));
    let app = app_router(auth, transaction_service, category_service, metrics_service).layer(
        // Dev-server origins: the Angular dev server serves the UI on :4200
        // while the API listens on :8080, so browsers need explicit CORS.
        // NOTE: allow_origin overwrites on each call — pass all origins as
        // one array (tower-http AllowOrigin::list semantics).
        CorsLayer::new()
            .allow_origin([
                "http://localhost:4200"
                    .parse::<axum::http::HeaderValue>()
                    .expect("valid origin"),
                "http://127.0.0.1:4200"
                    .parse::<axum::http::HeaderValue>()
                    .expect("valid origin"),
            ])
            .allow_methods(Any)
            .allow_headers(Any),
    );

    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .expect("must bind the listen address");
    eprintln!("fambank backend listening on {bind}");
    axum::serve(listener, app)
        .await
        .expect("server must run until shutdown");
}
