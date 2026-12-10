use std::future::Future;

/// Run an async I/O future (e.g. `reqwest` / `OneRecordClient`) on the appropriate runtime
/// for native (`tokio`) or web (`wasm-bindgen-futures`), resolving back inside GPUI's executor.
#[cfg(not(target_family = "wasm"))]
pub fn spawn_io<F, T>(fut: F) -> impl Future<Output = T>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    use std::sync::OnceLock;
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
            .expect("Failed to initialize Tokio runtime")
    });
    let (tx, rx) = futures::channel::oneshot::channel();
    rt.spawn(async move {
        let res = fut.await;
        let _ = tx.send(res);
    });
    async move { rx.await.expect("Tokio I/O task panicked") }
}

#[cfg(target_family = "wasm")]
pub fn spawn_io<F, T>(fut: F) -> impl Future<Output = T>
where
    F: Future<Output = T> + 'static,
    T: 'static,
{
    let (tx, rx) = futures::channel::oneshot::channel();
    wasm_bindgen_futures::spawn_local(async move {
        let res = fut.await;
        let _ = tx.send(res);
    });
    async move { rx.await.expect("WASM I/O task cancelled") }
}
