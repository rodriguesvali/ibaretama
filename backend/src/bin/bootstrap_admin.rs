use std::env;
use std::time::Duration;

use ibaretama::{
    bootstrap::MIGRATOR,
    identity::{
        adapters::outbound::{google_oidc::GOOGLE_ISSUER_URL, pg_repository::PgIdentityRepository},
        domain::ExternalIdentity,
    },
};
use sqlx::postgres::PgPoolOptions;

struct CliArgs {
    issuer: String,
    subject: String,
    name: String,
    email: Option<String>,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<CliArgs, String> {
    let mut issuer = GOOGLE_ISSUER_URL.to_string();
    let mut subject: Option<String> = None;
    let mut name: Option<String> = None;
    let mut email: Option<String> = None;

    let mut iter = args.skip(1);
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--issuer" => issuer = iter.next().ok_or("missing value for --issuer")?,
            "--subject" => subject = Some(iter.next().ok_or("missing value for --subject")?),
            "--name" => name = Some(iter.next().ok_or("missing value for --name")?),
            "--email" => email = Some(iter.next().ok_or("missing value for --email")?),
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    Ok(CliArgs {
        issuer,
        subject: subject.ok_or("required flag missing: --subject <GOOGLE_SUB>")?,
        name: name.ok_or("required flag missing: --name <FULL_NAME>")?,
        email,
    })
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();

    let args = parse_args(env::args()).map_err(|msg| {
        format!(
            "{msg}\nUsage: bootstrap-admin --subject <GOOGLE_SUB> --name <FULL_NAME> [--email <EMAIL>] [--issuer <ISSUER_URL>]"
        )
    })?;

    let database_url = env::var("DATABASE_URL")
        .map_err(|_| "missing required environment variable: DATABASE_URL")?;

    let identity = ExternalIdentity::new(args.issuer, args.subject)?;

    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&database_url)
        .await?;

    MIGRATOR.run(&pool).await?;

    let repo = PgIdentityRepository::new(pool);
    let admin = repo
        .bootstrap_first_admin(&identity, &args.name, args.email.as_deref())
        .await?;

    println!(
        "First ADMIN provisioned successfully: user_id={} role={} session_version={}",
        admin.id.into_inner(),
        admin.role.as_str(),
        admin.session_version
    );
    println!("Reminder: remove any temporary bootstrap variables or secrets from the environment.");

    Ok(())
}
