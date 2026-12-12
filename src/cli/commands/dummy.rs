use rustress::dummy::server::DummyServer;

/// Start the built-in test HTTP server.
pub async fn run(port: u16, bind: std::net::IpAddr) -> anyhow::Result<()> {
    let server = DummyServer::new(port).with_bind(bind);
    server.run().await?;
    Ok(())
}
