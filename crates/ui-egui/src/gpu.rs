//! Card wrapper around [`bimcraft_ui_gpu::gpu::Gpu`] tying in the retained 2D canvas pipeline.

use eframe::egui_wgpu::{RenderState, wgpu};

pub use bimcraft_ui_gpu::gpu::*;

/// The window's use of the card: whether the user asked for it, the wgpu state it would be made on (none where the window has
/// no wgpu device, as in every test), the card once it's made, and why the last picture was drawn on the processor, if it was.
pub struct Card {
    pub wanted: bool,
    pub state: Option<RenderState>,
    pub gpu: Option<Gpu>,
    pub note: Option<String>,
    /// The card was tried and can't draw the 3D view.
    pub(crate) failed: bool,
    /// How the 2D canvas draws its kept triangles, on the card egui draws on: made the first time, whatever the 3D view's setting.
    pub(crate) canvas: Option<std::sync::Arc<crate::retained::Pipeline>>,
}

/// Wanted from the start: a window with a card draws on it unless the user says otherwise.
impl Default for Card {
    fn default() -> Card {
        Card { wanted: true, state: None, gpu: None, note: None, failed: false, canvas: None }
    }
}

impl Card {
    /// A card already made, as a test has one.
    #[cfg(test)]
    pub(crate) fn with(gpu: Gpu) -> Card {
        Card { wanted: true, gpu: Some(gpu), ..Card::default() }
    }

    /// How the 2D canvas's triangles are drawn on the window's card; none in a window with no wgpu device, as in every test.
    pub(crate) fn canvas(&mut self) -> Option<std::sync::Arc<crate::retained::Pipeline>> {
        if self.canvas.is_none()
            && let Some(state) = &self.state
        {
            self.canvas = Some(std::sync::Arc::new(crate::retained::Pipeline::new(&state.device, &state.queue, state.target_format)));
        }
        self.canvas.clone()
    }

    /// The card a section's or an elevation's worker draws its pictures on, where the user wants the card and it hasn't failed:
    /// the window's device, which the worker makes a card of its own on.
    pub(crate) fn section_device(&self) -> Option<crate::section_worker::Device> {
        let state = self.state.as_ref().filter(|s| self.wanted && !self.failed && s.adapter.get_info().backend != wgpu::Backend::Gl)?;
        Some(crate::section_worker::Device { device: state.device.clone(), queue: state.queue.clone() })
    }

    /// Whether there is a card the user can ask for.
    pub fn available(&self) -> bool {
        self.gpu.is_some() || (self.state.is_some() && !self.failed)
    }

    /// The card's name, as the driver gives it.
    pub fn adapter(&self) -> Option<String> {
        self.gpu.as_ref().map(|g| g.adapter().to_string()).or_else(|| self.state.as_ref().map(|s| s.adapter.get_info().name))
    }

    /// The card, if it's wanted and there is one: made the first time (making it compiles its shaders, which a start with it
    /// off doesn't wait for). One that can't be made is said why in `note`, and not tried again.
    pub fn ready(&mut self) -> Option<&mut Gpu> {
        if self.wanted
            && self.gpu.is_none()
            && !self.failed
            && let Some(state) = &self.state
        {
            match Gpu::new(state) {
                Ok(gpu) => self.gpu = Some(gpu),
                Err(e) => (self.failed, self.note) = (true, Some(format!("the card failed: {e}"))),
            }
        }
        self.gpu.as_mut().filter(|_| self.wanted)
    }
}
