use arc_swap::ArcSwap;
use std::sync::Arc;
use tokio::sync::watch;

use crate::root::Config;

/// A shared handle to the current [`Config`].
///
/// Reading is lock-free. Cloning the handle is cheap and every clone sees the same
/// configuration.
#[derive(Clone)]
pub struct LiveConfig {
    inner: Arc<Inner>,
}

struct Inner {
    current: ArcSwap<Config>,
    sender: watch::Sender<Arc<Config>>,
}

impl LiveConfig {
    #[must_use]
    pub fn new(config: Config) -> Self {
        let config = Arc::new(config);
        Self {
            inner: Arc::new(Inner {
                current: ArcSwap::new(config.clone()),
                sender: watch::channel(config).0,
            }),
        }
    }

    /// Returns the configuration as it is right now.
    #[must_use]
    pub fn get(&self) -> Arc<Config> {
        self.inner.current.load_full()
    }

    /// Returns a receiver that is notified each time [`update`](Self::update) changes the
    /// configuration.
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<Arc<Config>> {
        self.inner.sender.subscribe()
    }

    /// Replaces the configuration and notifies subscribers.
    ///
    /// Nothing happens when `config` equals the current one, so reloading an unchanged file does
    /// not wake anyone up.
    pub fn update(&self, config: Config) {
        if **self.inner.current.load() == config {
            return;
        }

        let config = Arc::new(config);
        self.inner.current.store(config.clone());
        self.inner.sender.send_replace(config);
    }
}

impl std::fmt::Debug for LiveConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveConfig")
            .field("config", &*self.get())
            .finish()
    }
}
