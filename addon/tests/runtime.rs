//! The runtime the add-on runs in, not the one `#[tokio::test]` makes.

use std::time::Duration;

#[test]
fn the_add_ons_runtime_has_sockets_and_timers() {
    addon::runtime().unwrap().block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let (client, server) = tokio::join!(tokio::net::TcpStream::connect(at), listener.accept());
        client.unwrap();
        server.unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
    });
}
