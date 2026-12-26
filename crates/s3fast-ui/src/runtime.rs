use std::future::Future;
use std::sync::OnceLock;

use tokio::runtime::Runtime;
use tokio::sync::oneshot;

pub fn tokio_rt() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("s3fast-tokio")
            .build()
            .expect("failed to build Tokio runtime")
    })
}

pub fn spawn_tokio<F, T>(fut: F) -> oneshot::Receiver<T>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = oneshot::channel();
    tokio_rt().spawn(async move {
        let out = fut.await;
        let _ = tx.send(out);
    });
    rx
}
