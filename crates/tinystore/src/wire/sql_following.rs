//! What a client follows, over the protocol: a live query's changes, a log's
//! entries, a table's changes. A page is taken and sent as its parts, and the
//! next only once the client gave back the credit the last one took, so that
//! a slow client is owed a page and not a queue of them.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use crate::ErrorKind;
use crate::sql::Waker;
use crate::sync::lock;
use crate::wire::codec::Message;
use crate::wire::protocol::{Empty, Failure};
use crate::wire::{Answered, Link};

pub(super) type Followings = Mutex<HashMap<u32, Arc<Following>>>;

/// What a source gave, as the messages it goes in, and what holds its memory
/// until they went.
pub(super) struct Page {
    pub(super) parts: VecDeque<Vec<u8>>,
    pub(super) held: Box<dyn Any + Send>,
}

/// The next page of what is followed, when there is one; otherwise the waker
/// is called once there may be.
type Take = Box<dyn FnMut(&Waker) -> Option<crate::Result<Page>> + Send>;

/// What a client follows, taken on the session's workers a page at a time.
pub(crate) struct Following {
    link: Link,
    waker: Waker,
    /// None once the stream ended.
    take: Mutex<Option<Take>>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    credit: u64,
    /// There may be a page that was not looked for yet.
    rung: bool,
    /// A look is queued or under way.
    looking: bool,
    /// The parts of a page that wait for the client's credit, and what holds
    /// their memory.
    parts: VecDeque<Vec<u8>>,
    held: Option<Box<dyn Any + Send>>,
    begun: bool,
    ended: bool,
}

impl Following {
    /// Follows what `take` gives. It sends nothing until
    /// [`begin`](Following::begin), once the stream's RESPONSE went out.
    pub(super) fn of(
        link: Link,
        take: impl FnMut(&Waker) -> Option<crate::Result<Page>> + Send + 'static,
    ) -> Arc<Following> {
        let state = State { credit: link.credit, rung: true, ..State::default() };
        Arc::new_cyclic(|me: &Weak<Following>| {
            let woken = me.clone();
            let waker: Waker = Arc::new(move || {
                if let Some(following) = woken.upgrade() {
                    following.ring();
                }
            });
            Following { link, waker, take: Mutex::new(Some(Box::new(take))), state: Mutex::new(state) }
        })
    }

    /// Looks for the first page: the stream's RESPONSE went out.
    pub(crate) fn begin(self: &Arc<Self>) {
        self.state().begun = true;
        self.look_when_free();
    }

    fn ring(self: &Arc<Self>) {
        self.state().rung = true;
        self.look_when_free();
    }

    pub(super) fn grant(self: &Arc<Self>, credit: u32) {
        self.state().credit += u64::from(credit);
        self.flush();
        self.look_when_free();
    }

    /// Queues a look for the next page, once the client gave back all the
    /// last one took: it asks for the next so.
    fn look_when_free(self: &Arc<Self>) {
        let mut state = self.state();
        let taken = state.parts.is_empty() && state.credit >= self.link.credit;
        if !state.begun || state.ended || state.looking || !state.rung || !taken {
            return;
        }
        (state.looking, state.rung) = (true, false);
        drop(state);
        let following = Arc::clone(self);
        (self.link.spawn)(Box::new(move || following.look()));
    }

    fn look(self: &Arc<Self>) {
        let taken = match lock(&self.take).as_mut() {
            Some(take) => take(&self.waker),
            None => return,
        };
        match taken {
            None => {}
            Some(Ok(page)) => {
                let mut state = self.state();
                // what comes after it is asked for once it was given back
                (state.parts, state.held, state.rung) = (page.parts, Some(page.held), true);
            }
            Some(Err(error)) if error.kind() == ErrorKind::Closed => return self.close(Ok(Empty {}.encode())),
            Some(Err(error)) => return self.close(Err(Failure::from(error))),
        }
        self.state().looking = false;
        self.flush();
        self.look_when_free();
    }

    /// Sends the parts that wait, in order, as far as the client's credit
    /// takes them.
    fn flush(&self) {
        let mut state = self.state();
        while let Some(size) = state.parts.front().map(|part| part.len() as u64) {
            if state.ended || size > state.credit {
                return;
            }
            state.credit -= size;
            if let Some(part) = state.parts.pop_front() {
                (self.link.send)(part);
            }
        }
        state.held = None;
    }

    /// Ends the stream without a frame; says whether it was going.
    pub(super) fn end(&self) -> bool {
        {
            let mut state = self.state();
            if std::mem::replace(&mut state.ended, true) {
                return false;
            }
            (state.parts, state.held) = (VecDeque::new(), None);
        }
        drop(lock(&self.take).take());
        true
    }

    pub(super) fn close(&self, last: Answered) {
        if self.end() {
            (self.link.finish)(last);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }
}
