//! Runs the `dian-ubl` HTTP service.
//!
//! Configuration is environment-only, so that a deployment never needs a config
//! file next to the binary:
//!
//! - `DIAN_UBL_HTTP_ADDR` — listen address, default `127.0.0.1:8088`.
//!   The default is loopback on purpose: exposing it needs a deliberate act.
//! - `DIAN_TECHNICAL_KEY` — the DIAN technical key. Optional; without it the
//!   CUFE is only shape-checked, and `GET /salud` says so.
//! - `DIAN_UBL_HTTP_BODY_LIMIT` — max request body in bytes.

use std::process::ExitCode;

use dian_ubl::cufe::TechnicalKey;
use dian_ubl::http::{DEFAULT_BODY_LIMIT_BYTES, EstadoServicio, enrutador};

const DIRECCION_ENV: &str = "DIAN_UBL_HTTP_ADDR";
const LIMITE_ENV: &str = "DIAN_UBL_HTTP_BODY_LIMIT";
const DIRECCION_POR_DEFECTO: &str = "127.0.0.1:8088";

#[tokio::main]
async fn main() -> ExitCode {
    let direccion =
        std::env::var(DIRECCION_ENV).unwrap_or_else(|_| DIRECCION_POR_DEFECTO.to_owned());

    let limite = match std::env::var(LIMITE_ENV) {
        Ok(valor) => match valor.parse::<usize>() {
            Ok(bytes) => bytes,
            Err(_) => {
                eprintln!("{LIMITE_ENV} no es un número de bytes válido: {valor:?}");
                return ExitCode::from(2);
            }
        },
        Err(_) => DEFAULT_BODY_LIMIT_BYTES,
    };

    // A malformed key is fatal; an absent one is not. Starting with a key that
    // does not parse would silently downgrade every CUFE check.
    let estado = match TechnicalKey::from_env() {
        Ok(clave) => EstadoServicio::con_clave(clave),
        Err(dian_ubl::cufe::TechnicalKeyError::MissingEnv(_)) => {
            eprintln!(
                "aviso: sin DIAN_TECHNICAL_KEY. El CUFE solo se revisa de forma, no se recalcula."
            );
            EstadoServicio::sin_clave()
        }
        Err(error) => {
            eprintln!("DIAN_TECHNICAL_KEY está presente pero no es válida: {error}");
            return ExitCode::from(2);
        }
    }
    .con_limite_de_cuerpo(limite);

    let verifica = estado.verifica_cufe();
    let app = enrutador(estado);

    let escucha = match tokio::net::TcpListener::bind(&direccion).await {
        Ok(escucha) => escucha,
        Err(error) => {
            eprintln!("no pude escuchar en {direccion}: {error}");
            return ExitCode::from(3);
        }
    };

    eprintln!(
        "dian-ubl-http {} escuchando en {direccion} (verifica CUFE: {verifica}, límite {limite} bytes)",
        env!("CARGO_PKG_VERSION")
    );

    if let Err(error) = axum::serve(escucha, app)
        .with_graceful_shutdown(apagado())
        .await
    {
        eprintln!("el servidor terminó con error: {error}");
        return ExitCode::from(3);
    }
    ExitCode::SUCCESS
}

/// Waits for Ctrl-C so that a container stop is not a hard kill.
async fn apagado() {
    if tokio::signal::ctrl_c().await.is_err() {
        // Without a signal handler the process simply runs until killed;
        // that is worse than exiting, but not a reason to fail at startup.
        std::future::pending::<()>().await;
    }
}
