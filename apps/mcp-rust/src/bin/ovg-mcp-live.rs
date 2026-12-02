//! Native replacement for `apps/mcp/live_server.py`: local stdio MCP for a
//! paired live GIS workspace. No GIS account secret; OVG_BRIDGE_BASE, OVG_BRIDGE_SESSION,
//! OVG_BRIDGE_TOKEN (and OVG_BRIDGE_DEV=1 for the loopback fixture) come from the host.
//! UNVERIFIED: not compiled or run in this pass. The Python server was retired (archived ref backup/085-before-python-retirement-20261202).
use openvietgis_mcp_rust::{bridge::{self, BridgeClient, BridgeSettings}, policy::GIS_INSTRUCTIONS, stdio};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = BridgeClient::new(BridgeSettings::from_env()?)?;
    let info = stdio::Info { name: "OpenVietGIS Live Workspace", version: env!("CARGO_PKG_VERSION"), instructions: GIS_INSTRUCTIONS };
    stdio::serve(info, bridge::tools(), move |name, args| {
        let client = client.clone();
        async move { bridge::call(&client, &name, &args).await }
    }).await?;
    Ok(())
}
