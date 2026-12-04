//! The app that [`run!`](crate::run) names, as the kernel holds it.
//!
//! The kernel is compiled before the app, and RTIC's resources can't be generic: so the kernel
//! holds the app, with its store, behind `dyn`, and builds it through a function that `run!`
//! defines.

use alloc::{boxed::Box, string::String, vec::Vec};

use crate::App;
use crate::host::{Hosted, Platform};
use mseq_core::{Conductor, Context, Instruction, MidiMessage};

use crate::board::shelf::{Backend, Shelf};

/// The app with its store, as the kernel holds it.
pub type BoardApp = Box<dyn DynApp>;

/// What the kernel calls in the app: a [`Hosted`] app, on the board's store.
pub trait DynApp: Conductor + Send {
    /// The store, for the `flush` task.
    fn store(&mut self) -> &mut Shelf;
    /// What the screen shows, for the `screen` task.
    fn screen(&self, context: &Context) -> String;
}

impl<A: App<Backend> + Send> DynApp for Hosted<A, Backend> {
    fn store(&mut self) -> &mut Shelf {
        Hosted::store(self)
    }

    fn screen(&self, context: &Context) -> String {
        Hosted::screen(self, context)
    }
}

/// The sequencer drives the app through mseq_core, which takes a sized `Conductor`.
impl Conductor for BoardApp {
    fn init(&mut self, context: &mut Context) -> Vec<Instruction> {
        (**self).init(context)
    }

    fn update(&mut self, context: &mut Context) -> Vec<Instruction> {
        (**self).update(context)
    }

    fn handle_input(
        &mut self,
        input_id: usize,
        input: MidiMessage,
        context: &Context,
    ) -> Vec<Instruction> {
        (**self).handle_input(input_id, input, context)
    }

    fn context_changed(&mut self, context: &Context) {
        (**self).context_changed(context)
    }
}

/// Builds the app `A` on the store: what the function that `run!` defines does.
pub fn host<A: App<Backend> + Send + 'static>(store: Shelf, platform: Platform) -> BoardApp {
    Box::new(Hosted::<A, Backend>::new(store, platform))
}

/// The package of the app's firmware, for the boot banner.
pub struct Package {
    /// The package's name, from its manifest.
    pub name: &'static str,
    /// The package's version, from its manifest.
    pub version: &'static str,
}

unsafe extern "Rust" {
    /// Defined by `run!`, in the app's firmware.
    fn __mseq_rt_new(store: Shelf, platform: Platform) -> BoardApp;
    /// Defined by `run!`, in the app's firmware.
    fn __mseq_rt_package() -> Package;
}

/// Builds the app that `run!` names, on the store.
pub fn new_app(store: Shelf, platform: Platform) -> BoardApp {
    // SAFETY: `run!` defines the function with this very signature, from the same types.
    unsafe { __mseq_rt_new(store, platform) }
}

/// The package of the app's firmware: where `run!` is.
pub fn package() -> Package {
    // SAFETY: as for `new_app`.
    unsafe { __mseq_rt_package() }
}
