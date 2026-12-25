use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub struct SubscriberHealth {
    running: AtomicBool,
}

impl SubscriberHealth {
    pub fn set_running(&self, running: bool) {
        self.running.store(running, Ordering::Release);
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }
}
