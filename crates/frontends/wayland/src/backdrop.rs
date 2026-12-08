//! An invisible surface covering the output beneath the window, so that a click
//! anywhere outside it reaches this Frontend and ends the session. The click is
//! spent doing that; the window under the pointer never sees it.

use std::error::Error;

use smithay_client_toolkit::{
    compositor::CompositorState,
    dispatch2::Dispatch2,
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface},
    },
    shm::{
        Shm,
        slot::{Buffer, SlotPool},
    },
};
use wayland_client::{Connection, Proxy, QueueHandle, globals::GlobalList, protocol::wl_shm};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};

use crate::WaylandFrontend;

/// User data for objects that never send events.
pub(crate) struct Silent;

impl<I: Proxy> Dispatch2<I, WaylandFrontend> for Silent
where
    I: ViewportObject,
{
    fn event(
        &self,
        _: &mut WaylandFrontend,
        _: &I,
        _: I::Event,
        _: &Connection,
        _: &QueueHandle<WaylandFrontend>,
    ) {
    }
}

pub(crate) trait ViewportObject {}
impl ViewportObject for WpViewporter {}
impl ViewportObject for WpViewport {}

pub(crate) struct Backdrop {
    pub layer: LayerSurface,
    viewport: WpViewport,
    /// One transparent pixel, stretched by the viewport: covering an output
    /// then costs four bytes rather than a buffer its size.
    pixel: Buffer,
    /// The pixel's memory lives as long as its pool.
    _pool: SlotPool,
}

impl Backdrop {
    /// Must be created before the window: surfaces on one layer stack in the
    /// order they appear. None where the compositor has no viewporter.
    pub(crate) fn new(
        globals: &GlobalList,
        qh: &QueueHandle<WaylandFrontend>,
        compositor: &CompositorState,
        layer_shell: &LayerShell,
        shm: &Shm,
    ) -> Result<Option<Self>, Box<dyn Error>> {
        let Ok(viewporter) = globals.bind::<WpViewporter, _, _>(qh, 1..=1, Silent) else {
            return Ok(None);
        };
        let mut pool = SlotPool::new(4, shm)?;
        let (pixel, bytes) = pool.create_buffer(1, 1, 4, wl_shm::Format::Argb8888)?;
        bytes.fill(0);

        let surface = compositor.create_surface(qh);
        let viewport = viewporter.get_viewport(&surface, qh, Silent);
        // Overlay, as the window is: a fullscreen client covers anything lower.
        let layer = layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("manifold-backdrop"),
            None,
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        Ok(Some(Self {
            layer,
            viewport,
            pixel,
            _pool: pool,
        }))
    }

    pub(crate) fn configure(&self, (width, height): (u32, u32)) {
        if width == 0 || height == 0 {
            return;
        }
        self.viewport.set_destination(width as i32, height as i32);
        let surface = self.layer.wl_surface();
        // Attaching an already attached buffer is refused, and harmlessly so.
        let _ = self.pixel.attach_to(surface);
        surface.damage_buffer(0, 0, 1, 1);
        self.layer.commit();
    }
}
