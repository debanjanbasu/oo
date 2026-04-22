use std::sync::atomic::{AtomicBool, Ordering};

use crate::helpers::{
    async_utils::{now_epoch_millis, sleep_ms},
    spawn,
};

use super::{SYNC_QUEUE, SyncQueue, get_sync_queue};

impl SyncQueue {
    pub(super) fn notify(&self) -> &tokio::sync::Notify {
        self.notify.get_or_init(tokio::sync::Notify::new)
    }

    fn wake_notify(&self) -> &tokio::sync::Notify {
        self.wake_notify.get_or_init(tokio::sync::Notify::new)
    }

    pub(super) fn ensure_wake_worker(&self) {
        if self.wake_worker_started.swap(true, Ordering::SeqCst) {
            return;
        }
        spawn(async move {
            loop {
                let Some(queue) = SYNC_QUEUE.get() else {
                    return;
                };

                let scheduled_at = queue.next_wake_ms.load(Ordering::SeqCst);
                if scheduled_at == 0 {
                    queue.wake_notify().notified().await;
                    continue;
                }

                let delay = scheduled_at.saturating_sub(now_epoch_millis());
                tokio::select! {
                    () = sleep_ms(delay) => {
                        if queue
                            .next_wake_ms
                            .compare_exchange(scheduled_at, 0, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                        {
                            queue.notify().notify_one();
                        }
                    }
                    () = queue.wake_notify().notified() => {}
                }
            }
        });
    }

    pub(super) fn schedule_wake_if_earlier(&self, scheduled_at: u64) {
        let mut current = self.next_wake_ms.load(Ordering::SeqCst);
        loop {
            if current != 0 && current <= scheduled_at {
                return;
            }
            match self.next_wake_ms.compare_exchange(
                current,
                scheduled_at,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => {
                    self.ensure_wake_worker();
                    self.wake_notify().notify_one();
                    return;
                }
                Err(observed) => current = observed,
            }
        }
    }
}

pub fn start_background_processor() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    spawn(async move {
        let queue = get_sync_queue();
        queue.ensure_wake_worker();
        loop {
            queue.notify().notified().await;
            // Drain loop: keep processing while new work arrived during the last run.
            // The `recheck` flag is set by `notify_enqueue` when we're mid-drain.
            loop {
                queue.recheck.store(false, Ordering::SeqCst);
                queue.process_queue().await;
                if !queue.recheck.load(Ordering::SeqCst) {
                    break;
                }
            }
        }
    });
}
