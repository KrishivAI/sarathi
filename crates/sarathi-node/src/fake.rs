// SPDX-License-Identifier: Apache-2.0
//! A stand-in for a JavaScript function.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use sarathi::tools::BoxFuture;
use tokio::sync::oneshot;

use crate::callback::{Callback, Gone};

type Answer = dyn Fn(&str) -> Option<String> + Send + Sync;

/// Answers with a closure; where that gives `None`, the call is open until it is cancelled.
pub(crate) struct Fake {
    answer: Box<Answer>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    seen: Vec<String>,
    open: HashMap<u32, oneshot::Sender<String>>,
}

impl Fake {
    pub(crate) fn new(
        answer: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            answer: Box::new(answer),
            state: Mutex::default(),
        })
    }

    /// The inputs of the calls, and `cancel` for each cancel, in order.
    pub(crate) fn seen(&self) -> Vec<String> {
        self.lock().seen.clone()
    }

    /// Drops the open calls, as the end of an event loop does.
    pub(crate) fn end(&self) {
        self.lock().open.clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Callback for Fake {
    fn call(&self, call: u32, input: String) -> BoxFuture<'_, Result<String, Gone>> {
        Box::pin(async move {
            let answer = (self.answer)(&input);
            let (send, receive) = oneshot::channel();
            {
                let mut state = self.lock();
                state.seen.push(input);
                match answer {
                    Some(answer) => return Ok(answer),
                    None => state.open.insert(call, send),
                };
            }
            receive.await.map_err(|_| Gone)
        })
    }

    fn cancel(&self, call: u32) {
        let mut state = self.lock();
        state.seen.push("cancel".to_owned());
        if let Some(open) = state.open.remove(&call) {
            // The caller may be gone, as in Node.
            let _ = open.send("cancelled".to_owned());
        }
    }
}
