pub mod accessory;
pub mod capture;
pub mod mypatterns;
pub mod profile;
pub mod protocol;
pub mod session;
pub mod sim;
pub mod usb;
#[cfg(feature = "ble")]
pub mod skitch;
pub mod wlan;

/// Each transfer gets its own stop request. Once writing has started,
/// finish that file and its receipt, even if the user stops the queue.
#[derive(Clone, Debug, Default)]
pub struct SendStop(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl SendStop {
    pub fn request(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }

    pub fn requested(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }

    fn check(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.requested(), "{}", crate::i18n::tr("Stopped"));
        Ok(())
    }
}
