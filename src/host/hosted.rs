//! The app with its store: what a platform runs.

use alloc::{string::String, vec::Vec};

use mseq_core::{Conductor, Context, Instruction, MidiMessage};
use objshelf::{ObjShelf, backend::Backend};

use super::Platform;
use crate::App;

/// An app with its store: the [`Conductor`] that a platform runs, passing the store to each of the
/// app's calls.
///
/// For the platforms: an app only implements [`App`].
pub struct Hosted<A, B: Backend> {
    app: A,
    store: ObjShelf<B>,
}

impl<A: App<B>, B: Backend> Hosted<A, B> {
    /// Builds the app on the store, mounted, once `platform` is what [`flush`](crate::flush),
    /// [`mode`](crate::mode) and [`seed`](crate::seed) give it.
    pub fn new(mut store: ObjShelf<B>, platform: Platform) -> Self {
        platform.install();
        let app = A::new(&mut store);
        Self { app, store }
    }

    /// The store, for the platform to write its changes, under the lock that holds this.
    pub fn store(&mut self) -> &mut ObjShelf<B> {
        &mut self.store
    }

    /// What the screen shows now: see [`App::screen`].
    pub fn screen(&self, context: &Context) -> String {
        self.app.screen(context)
    }

    /// The app, for a caller that reads its state, as the tests do.
    pub fn app(&self) -> &A {
        &self.app
    }
}

impl<A: App<B>, B: Backend> Conductor for Hosted<A, B> {
    fn init(&mut self, context: &mut Context) -> Vec<Instruction> {
        self.app.init(context, &mut self.store)
    }

    fn update(&mut self, context: &mut Context) -> Vec<Instruction> {
        self.app.update(context, &mut self.store)
    }

    fn handle_input(
        &mut self,
        input_id: usize,
        input: MidiMessage,
        context: &Context,
    ) -> Vec<Instruction> {
        self.app
            .handle_input(input_id, input, context, &mut self.store)
    }

    fn context_changed(&mut self, context: &Context) {
        self.app.context_changed(context, &mut self.store);
    }
}
