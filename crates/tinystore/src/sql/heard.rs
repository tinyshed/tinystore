//! What the store logs of a database while a test runs, for the tests of sql.

use std::fmt;
use std::sync::{Arc, Mutex};

use tracing_subscriber::layer::{Context, SubscriberExt};

use crate::sync::lock;

/// Runs `work`, and gives the warnings the store logged on this thread
/// meanwhile, which `work` may look at as they come.
pub(super) fn hearing<T>(work: impl FnOnce(&Heard) -> T) -> (T, Vec<String>) {
    let heard = Heard::default();
    // with one subscriber alive, tracing asks the thread that logs a line first whether anybody wants
    // it, and a test beside this one that heard nothing would answer for all
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    let subscriber = tracing_subscriber::registry().with(heard.clone());
    let done = tracing::subscriber::with_default(subscriber, || work(&heard));
    let said = heard.so_far();
    (done, said)
}

#[derive(Clone, Default)]
pub(super) struct Heard(Arc<Mutex<Vec<String>>>);

impl Heard {
    pub(super) fn so_far(&self) -> Vec<String> {
        lock(&self.0).clone()
    }
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Heard {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let about = event.metadata();
        if about.target() == "tinystore" && *about.level() == tracing::Level::WARN {
            let mut said = Said(String::new());
            event.record(&mut said);
            lock(&self.0).push(said.0);
        }
    }
}

/// An event's message.
struct Said(String);

impl tracing::field::Visit for Said {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}
