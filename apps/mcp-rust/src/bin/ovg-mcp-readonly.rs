//! Native replacement for `apps/mcp/server.py`: local stdio MCP, read-only,
//! fixed organization and project, scoped service credential from the environment
//! (OVG_ORG_ID, OVG_PROJECT_ID, OVG_SERVICE_TOKEN, optional OVG_API_BASE).
//! UNVERIFIED: not compiled or run in this pass. The Python server was retired (archived ref backup/085-before-python-retirement-20261202).
use openvietgis_mcp_rust::{gis_client::{self, GisClient, Settings}, policy::GIS_INSTRUCTIONS, stdio};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Fail closed before serving: a missing or malformed scope/credential never degrades to defaults.
    let client = GisClient::new(Settings::from_env()?)?;
    let info = stdio::Info { name: "OpenVietGIS", version: env!("CARGO_PKG_VERSION"), instructions: GIS_INSTRUCTIONS };
    stdio::serve(info, gis_client::tools(), move |name, args| {
        let client = client.clone();
        async move { gis_client::call(&client, &name, &args).await }
    }).await?;
    Ok(())
}
