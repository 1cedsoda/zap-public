/// Failures of the renderer. Bad scene data is not an error: degenerate primitives are skipped, and items
/// the tessellator rejects are left out and reported by `Renderer::prepare`.
#[inception::error]
pub enum RenderError {
    #[code("render.no_adapter")]
    #[description("No graphics adapter is available.")]
    NoAdapter {
        #[caused_by]
        source: wgpu::RequestAdapterError,
    },
    #[code("render.no_device")]
    #[description("The graphics adapter did not provide a device.")]
    NoDevice {
        #[caused_by]
        source: wgpu::RequestDeviceError,
    },
    #[code("render.too_large")]
    #[description(
        "The geometry of one layer, or the bodies of a scene, are more than the device takes in one buffer."
    )]
    TooLarge,
    #[code("render.empty_viewport")]
    #[description("The viewport has zero width or height.")]
    EmptyViewport,
    #[code("render.outside_viewport")]
    #[description("The pixel lies outside the viewport.")]
    OutsideViewport { x: u32, y: u32 },
    #[code("render.unsupported_format")]
    #[description("Images can only be read back from 8-bit RGBA or BGRA color targets.")]
    UnsupportedFormat,
    #[code("render.poll")]
    #[description("Waiting for the GPU failed.")]
    Poll {
        #[caused_by]
        source: wgpu::PollError,
    },
    #[code("render.map")]
    #[description("A readback buffer could not be mapped.")]
    Map {
        #[caused_by]
        source: wgpu::BufferAsyncError,
    },
    #[code("render.map_range")]
    #[description("A mapped readback buffer could not be read.")]
    MapRange {
        #[caused_by]
        source: wgpu::MapRangeError,
    },
    #[code("render.map_dropped")]
    #[description("The GPU dropped a readback request before completing it.")]
    MapDropped,
}
