// SPDX-License-Identifier: 0BSD
//! Instanced drawing in painter's order. The headless player never creates a device.
use ow_themes::{Canvas, Viewport};
use std::sync::Arc;
use wgpu::{Buffer, BufferUsages, Device, Queue, TextureFormat};

pub struct Renderer {
    pub device: Device,
    pub queue: Queue,
    pipeline: wgpu::RenderPipeline,
    previous: wgpu::Texture,
    globals: Buffer,
    commands: Buffer,
    masks: Buffer,
    uploaded_terrain_generation: Arc<()>,
    uploaded_terrain_revision: u64,
    images: Buffer,
    atlas: Buffer,
    generation: Arc<()>,
    uploaded_atlas_bytes: usize,
    bindings: Option<wgpu::BindGroup>,
}

fn storage(device: &Device, size: u64) -> Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("canvas storage"),
        size,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn previous_frame(device: &Device, format: TextureFormat, size: wgpu::Extent3d) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Legacy colour samples"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

impl Renderer {
    pub fn new(device: Device, queue: Queue, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("canvas.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Canvas"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("pixel"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport"),
            size: 80,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            previous: previous_frame(&device, format, wgpu::Extent3d::default()),
            globals,
            commands: storage(&device, 48),
            masks: storage(&device, 4),
            uploaded_terrain_generation: Arc::default(),
            uploaded_terrain_revision: 0,
            images: storage(&device, 4),
            atlas: storage(&device, 4),
            generation: Arc::default(),
            uploaded_atlas_bytes: 0,
            bindings: None,
            device,
            queue,
        }
    }

    /// The optional native control strip is in physical pixels, below or over the game.
    pub fn draw(
        &mut self,
        canvas: &Canvas,
        view: Viewport,
        target: &wgpu::TextureView,
        [width, height, game_height]: [u32; 3],
        controls: &[u32],
    ) -> Result<(), &'static str> {
        if width == 0
            || height == 0
            || game_height == 0
            || !controls.len().is_multiple_of(width as usize)
        {
            return Err("invalid canvas size");
        }
        let count = canvas.commands().len() as u32;
        let [hud, w, h, lookup] = canvas.legacy_globals();
        let [
            tile_columns,
            tile_linear_origin,
            map_width_px,
            map_bottom_px,
        ] = canvas.land_info();
        let globals = [
            view.width as i32,
            view.height as i32,
            view.center.0,
            view.center.1,
            width as i32,
            height as i32,
            game_height as i32,
            view.zoom_256.max(1),
            count as i32,
            canvas.pixels().len() as i32,
            (controls.len() / width as usize) as i32,
            0,
            tile_columns,
            tile_linear_origin,
            map_width_px,
            map_bottom_px,
            hud,
            w,
            h,
            lookup,
        ];
        let commands = bytemuck::cast_slice(canvas.commands());
        let masks = canvas.masks();
        let terrain = canvas.terrain();
        let offset = terrain.len().next_multiple_of(4);
        let pixels = bytemuck::cast_slice(canvas.pixels());
        let strip = bytemuck::cast_slice(controls);
        let limit = u64::from(self.device.limits().max_storage_buffer_binding_size);
        let (generation, assets) = canvas.atlas();
        if !Arc::ptr_eq(generation, &self.generation) || assets.len() as u64 > self.atlas.size() {
            self.generation = generation.clone();
            self.uploaded_atlas_bytes = 0;
        }
        // Growing the separate sprite atlas does not evict the terrain.
        let refill_terrain = (offset + masks.len()) as u64 > self.masks.size();
        for (buffer, len) in [
            (&mut self.atlas, assets.len()),
            (&mut self.commands, commands.len()),
            (&mut self.masks, offset + masks.len()),
            (&mut self.images, pixels.len() + strip.len()),
        ] {
            let bytes = (len as u64).next_multiple_of(4);
            if bytes > limit {
                return Err("canvas exceeds GPU buffer limit");
            }
            if bytes > buffer.size() {
                *buffer = storage(&self.device, bytes.next_power_of_two().min(limit));
                self.bindings = None;
            }
        }
        // Only newly encountered images and palettes cross the bus.
        if self.uploaded_atlas_bytes < assets.len() {
            self.queue.write_buffer(
                &self.atlas,
                self.uploaded_atlas_bytes as u64,
                &assets[self.uploaded_atlas_bytes..],
            );
            self.uploaded_atlas_bytes = assets.len();
        }
        let (generation, base_revision, revision, ranges) = canvas.terrain_updates();
        // Full upload after a seek, buffer replacement or skipped batch.
        if refill_terrain
            || !Arc::ptr_eq(&self.uploaded_terrain_generation, generation)
            || (self.uploaded_terrain_revision != revision
                && self.uploaded_terrain_revision != base_revision)
        {
            self.write_mask(0, terrain);
            self.uploaded_terrain_generation = generation.clone();
        } else if self.uploaded_terrain_revision != revision {
            for range in ranges {
                self.write_mask(range.start as u64, &terrain[range.clone()]);
            }
        }
        self.uploaded_terrain_revision = revision;
        if !masks.is_empty() {
            self.write_mask(offset as u64, masks);
        }
        let texture = target.texture();
        if !canvas.samples().is_empty() {
            if !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) {
                return Err("Legacy effects require a readable render target");
            }
            if self.previous.size() != texture.size() {
                self.previous = previous_frame(&self.device, texture.format(), texture.size());
                self.bindings = None;
            }
        }
        let group = self.bindings.get_or_insert_with(|| {
            let mut slot = 0;
            let entries =
                [&self.globals, &self.commands, &self.masks, &self.images].map(|buffer| {
                    let binding = slot;
                    slot += 1;
                    wgpu::BindGroupEntry {
                        binding,
                        resource: buffer.as_entire_binding(),
                    }
                });
            let previous = self.previous.create_view(&Default::default());
            let mut entries = entries.to_vec();
            entries.push(wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&previous),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 5,
                resource: self.atlas.as_entire_binding(),
            });
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Canvas"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &entries,
            })
        });
        self.queue
            .write_buffer(&self.globals, 0, bytemuck::cast_slice(&globals));
        self.queue.write_buffer(&self.commands, 0, commands);
        self.queue.write_buffer(&self.images, 0, pixels);
        self.queue
            .write_buffer(&self.images, pixels.len() as u64, strip);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut start = 0;
        let end = count + u32::from(!controls.is_empty());
        // A dependent sprite must see earlier draws, including other overlapping effects.
        for &(stop, [x, y, w, h]) in canvas.samples().iter().chain(&[(end, [0; 4])]) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Replay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: if start == 0 {
                            wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &*group, &[]);
            pass.draw(0..6, start..stop);
            drop(pass);
            if stop == end {
                break;
            }
            start = stop;
            let scale = |v: i32, physical: u32, logical: usize| {
                (v as u32 * physical).div_ceil(logical as u32)
            };
            let left = scale(x, width, view.width);
            let top = scale(y, game_height, view.height);
            let origin = wgpu::Origin3d {
                x: left,
                y: top,
                z: 0,
            };
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    origin,
                    ..texture.as_image_copy()
                },
                wgpu::TexelCopyTextureInfo {
                    origin,
                    ..self.previous.as_image_copy()
                },
                wgpu::Extent3d {
                    width: scale(x + w, width, view.width) - left,
                    height: scale(y + h, game_height, view.height) - top,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.queue.submit([encoder.finish()]);
        Ok(())
    }

    fn write_mask(&self, offset: u64, bytes: &[u8]) {
        // A mask may end on a byte boundary. Queue writes must end on a dword.
        let aligned = bytes.len() & !3;
        self.queue
            .write_buffer(&self.masks, offset, &bytes[..aligned]);
        if aligned < bytes.len() {
            let mut tail = [0; 4];
            tail[..bytes.len() - aligned].copy_from_slice(&bytes[aligned..]);
            self.queue
                .write_buffer(&self.masks, offset + aligned as u64, &tail);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn canvas_shader_is_valid() {
        use wgpu::naga::{
            front::wgsl,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        let module = wgsl::parse_str(include_str!("canvas.wgsl")).unwrap();
        Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .unwrap();
    }
}
