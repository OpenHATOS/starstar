//! A listener serving only the printer routes, on an ephemeral port.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use starstar_api::connect::{ConnectHub, ConnectLimits, MemoryConnectStore};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

pub const FINGERPRINT: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567ABCDEFGHIJKLMNOPQR";
pub const TOKEN: &str = "0123456789abcdefghij";
pub const PRINTER: &str = "mk4";

pub struct TestServer {
    pub addr: SocketAddr,
    pub hub: Arc<ConnectHub>,
    task: JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub async fn start() -> TestServer {
    start_with(ConnectLimits::default()).await
}

pub async fn start_with(limits: ConnectLimits) -> TestServer {
    let store = Arc::new(MemoryConnectStore::default());
    store.insert(FINGERPRINT, PRINTER, TOKEN);
    let hub = ConnectHub::new(store.clone(), limits);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = starstar_api::connect::router(hub.clone());
    let task = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    TestServer { addr, hub, task }
}

/// Polls until `check` holds; fails the test after two seconds.
pub async fn wait_for(what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for: {what}");
}
