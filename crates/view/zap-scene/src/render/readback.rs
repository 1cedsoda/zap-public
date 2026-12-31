//! Copying a texture region back to the CPU.
//!
//! Mapping completes through a callback, and what drives the callback differs by backend:
//!
//! - native (Vulkan, Metal, DX12, GL): `Device::poll` with a wait blocks until the copy is done and runs the
//!   callback;
//! - WebGPU in the browser: the browser runs the callback from its event loop; `poll` does nothing;
//! - WebGL2 in the browser: `poll` cannot wait (it fails), and the GL backend completes the map only in a
//!   later non-blocking `poll`, once the browser has had a turn of its event loop (fence status in WebGL is
//!   updated only between tasks).
//!
//! So a readback is a [`Pending`] request: [`Pending::poll`] drives the device once without waiting and
//! returns the pixels when they are there, which works on every backend when called again on a later
//! frame (the way an immediate-mode UI asks for a repaint until a pick arrives). [`Pending::wait`] is the
//! convenience for native code and WebGPU.

use futures_channel::oneshot;

use crate::render::RenderError;

/// A copy of a texture region on its way to the CPU.
#[derive(Debug)]
pub(crate) struct Pending {
    buffer: wgpu::Buffer,
    receiver: oneshot::Receiver<Result<(), wgpu::BufferAsyncError>>,
    row: u32,
    padded_row: u32,
    height: u32,
}

/// Starts reading the pixels of `width` x `height` at `(x, y)` of `texture`: encodes the copy, submits it
/// and asks for the map.
pub(crate) fn start(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    (x, y): (u32, u32),
    (width, height): (u32, u32),
    bytes_per_pixel: u32,
) -> Pending {
    let row = width * bytes_per_pixel;
    let padded_row = padded_row(row);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("zap-scene readback"),
        size: u64::from(padded_row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("zap-scene readback"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let (sender, receiver) = oneshot::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
        // The receiver is only gone if the caller dropped the request; nothing to report then.
        let _ = sender.send(result);
    });
    Pending {
        buffer,
        receiver,
        row,
        padded_row,
        height,
    }
}

impl Pending {
    /// Drives the device once without waiting; the pixels (rows top to bottom, no padding) once the map
    /// is done, `None` while it is not. Call again later (next frame) on `None`.
    pub(crate) fn poll(&mut self, device: &wgpu::Device) -> Option<Result<Vec<u8>, RenderError>> {
        if let Err(source) = device.poll(wgpu::PollType::Poll) {
            return Some(Err(RenderError::poll(source)));
        }
        match self.receiver.try_recv() {
            Ok(None) => None,
            Ok(Some(Ok(()))) => Some(self.finish()),
            Ok(Some(Err(source))) => Some(Err(RenderError::map(source))),
            Err(oneshot::Canceled) => Some(Err(RenderError::map_dropped())),
        }
    }

    /// Waits for the pixels: a blocking poll on native backends; in the browser only the callback is
    /// awaited, which WebGPU completes by itself. On WebGL2 use [`Pending::poll`] from frame to frame.
    pub(crate) async fn wait(mut self, device: &wgpu::Device) -> Result<Vec<u8>, RenderError> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(source) = device.poll(wgpu::PollType::wait_indefinitely()) {
            return Err(RenderError::poll(source));
        }
        #[cfg(target_arch = "wasm32")]
        if let Err(source) = device.poll(wgpu::PollType::Poll) {
            return Err(RenderError::poll(source));
        }
        match (&mut self.receiver).await {
            Ok(Ok(())) => self.finish(),
            Ok(Err(source)) => Err(RenderError::map(source)),
            Err(oneshot::Canceled) => Err(RenderError::map_dropped()),
        }
    }

    fn finish(&self) -> Result<Vec<u8>, RenderError> {
        let pixels = {
            let view = match self.buffer.slice(..).get_mapped_range() {
                Ok(view) => view,
                Err(source) => return Err(RenderError::map_range(source)),
            };
            unpad(&view, self.row, self.padded_row, self.height)
        };
        self.buffer.unmap();
        Ok(pixels)
    }
}

/// Bytes per row in the copy buffer: wgpu requires a multiple of `COPY_BYTES_PER_ROW_ALIGNMENT`.
pub(crate) fn padded_row(row: u32) -> u32 {
    row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT
}

/// The rows of a padded copy without their padding.
pub(crate) fn unpad(padded: &[u8], row: u32, padded_row: u32, height: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(row as usize * height as usize);
    for line in padded.chunks(padded_row as usize).take(height as usize) {
        pixels.extend_from_slice(line.get(..row as usize).unwrap_or(line));
    }
    pixels
}

#[cfg(test)]
mod tests;
