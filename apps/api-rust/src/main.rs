//! Binary entry point for `openvietgis-api-rust` with graceful SIGINT/SIGTERM shutdown.

use openvietgis_api_rust::{build_router, init_tracing, AppConfig, AppState};
use ovg_storage::DbPool;
use tokio::net::TcpListener;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next();
    if mode.as_deref() == Some(std::ffi::OsStr::new("--house-numbering-import")) {
        if args.next().is_some() {
            return Err("unexpected import argument".into());
        }
        #[cfg(feature = "house-numbering")]
        return openvietgis_api_rust::house_numbering_import_cli();
        #[cfg(not(feature = "house-numbering"))]
        return Err("house-numbering module is disabled".into());
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--house-numbering-export")) {
        if args.next().is_some() {
            return Err("unexpected export argument".into());
        }
        #[cfg(feature = "house-numbering")]
        return openvietgis_api_rust::house_numbering_export_cli();
        #[cfg(not(feature = "house-numbering"))]
        return Err("house-numbering module is disabled".into());
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--healthcheck")) {
        if args.next().is_some() {
            return Err("unexpected healthcheck argument".into());
        }
        return healthcheck();
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--identity-migration")) {
        return openvietgis_api_rust::identity_migration_cli(args);
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--identity-account")) {
        return openvietgis_api_rust::identity_account_cli(args);
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--cad-adapter")) {
        let interpreter = args.next().ok_or("missing CAD interpreter")?;
        if args.next().is_some() {
            return Err("unexpected CAD adapter argument".into());
        }
        return openvietgis_api_rust::cad_adapter_cli(std::path::Path::new(&interpreter));
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--connector-transfer")) {
        let dir = args.next().ok_or("missing connector working directory")?;
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        return openvietgis_api_rust::connector_transfer_cli(std::path::Path::new(&dir));
    }
    let shapefile = mode.as_deref() == Some(std::ffi::OsStr::new("--inspect-shapefile"));
    if shapefile || mode.as_deref() == Some(std::ffi::OsStr::new("--inspect-geopackage")) {
        let request = args.next().ok_or("missing inspection request")?;
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        let path = std::path::Path::new(&request);
        return if shapefile {
            openvietgis_api_rust::inspect_shapefile_request(path)
        } else {
            openvietgis_api_rust::inspect_file_request(path)
        };
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--read-field-snapshot")) {
        let path = args.next().ok_or("missing GeoPackage")?;
        let digest = args.next().ok_or("missing digest")?;
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        return openvietgis_api_rust::field_snapshot::write_verified(
            std::path::Path::new(&path),
            digest.to_str().ok_or("invalid digest")?,
            std::io::stdout().lock(),
        );
    }
    openvietgis_api_rust::field_snapshot::register_current_server()?;
    serve()
}

/// Container health probe without curl: one loopback request to the readiness route.
fn healthcheck() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{Read, Write};
    use std::time::Duration;

    let port = std::env::var("OPENVIETGIS_BIND_ADDR")
        .or_else(|_| std::env::var("OVG_BIND_ADDR"))
        .ok()
        .and_then(|address| address.rsplit(':').next().map(str::to_owned))
        .unwrap_or_else(|| "8080".to_owned());
    let timeout = Duration::from_secs(3);
    let mut stream =
        std::net::TcpStream::connect_timeout(&format!("127.0.0.1:{port}").parse()?, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(
        b"GET /api/v1/ops/health/ready HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )?;
    let mut status = [0_u8; 12];
    stream.read_exact(&mut status)?;
    if status.ends_with(b" 200") {
        Ok(())
    } else {
        Err("api-rust is not ready".into())
    }
}

#[tokio::main]
async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let config = AppConfig::from_env();
    init_tracing(config.log_json);

    let db_pool = match &config.database_url {
        Some(url) => match DbPool::connect_lazy(url, config.db_pool.clone()) {
            Ok(pool) => {
                tracing::info!("configured lazy PostgreSQL/PostGIS pool");
                Some(pool)
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to configure database pool");
                None
            }
        },
        None => {
            tracing::warn!("DATABASE_URL not set; /api/v1/health/ready will report not_ready");
            None
        }
    };

    let bind_addr = config.bind_addr;
    let state = AppState::new(config, db_pool)?;
    let app = build_router(state);

    let listener = TcpListener::bind(bind_addr).await?;
    tracing::info!(addr = %bind_addr, "openvietgis-api-rust listening");

    // The peer address lets `forwarded::*` ignore forwarded-proxy headers from untrusted callers.
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    tracing::info!("openvietgis-api-rust shutdown complete");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
