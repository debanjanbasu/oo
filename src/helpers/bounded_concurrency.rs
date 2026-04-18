use std::{future::Future, sync::Arc};

use tokio::sync::{Semaphore, mpsc};

use crate::helpers::spawn;

pub async fn map_bounded<T, I, F, Fut, R>(items: I, limit: usize, task_fn: F) -> (Vec<R>, usize)
where
    I: IntoIterator<Item = T>,
    T: 'static,
    F: Fn(T) -> Fut + 'static,
    Fut: Future<Output = R> + 'static,
    R: 'static,
{
    map_bounded_with_semaphore(items, Arc::new(Semaphore::new(limit.max(1))), task_fn).await
}

pub async fn map_bounded_with_semaphore<T, I, F, Fut, R>(
    items: I,
    semaphore: Arc<Semaphore>,
    task_fn: F,
) -> (Vec<R>, usize)
where
    I: IntoIterator<Item = T>,
    T: 'static,
    F: Fn(T) -> Fut + 'static,
    Fut: Future<Output = R> + 'static,
    R: 'static,
{
    let items: Vec<T> = items.into_iter().collect();
    let total = items.len();
    if total == 0 {
        return (Vec::new(), 0);
    }

    let task_fn = Arc::new(task_fn);
    let (tx, mut rx) = mpsc::unbounded_channel();

    for item in items {
        let semaphore = Arc::clone(&semaphore);
        let task_fn = Arc::clone(&task_fn);
        let tx = tx.clone();
        spawn(async move {
            let Ok(_permit) = semaphore.acquire_owned().await else {
                return;
            };
            let output = task_fn(item).await;
            let _ = tx.send(output);
        });
    }
    drop(tx);

    let mut outputs = Vec::with_capacity(total);
    while let Some(output) = rx.recv().await {
        outputs.push(output);
    }
    let dropped = total.saturating_sub(outputs.len());

    (outputs, dropped)
}
