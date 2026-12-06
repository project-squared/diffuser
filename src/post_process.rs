use bytemuck::{Pod, Zeroable};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PostProcessEffect {
    #[default]
    None,
    Scanlines,
    Glitch,
    ChromaticAberration,
    Bloom,
    CrtCurvature,
    Pixelate,
    FilmGrain,
}

impl PostProcessEffect {
    pub const ALL: [Self; 8] = [
        Self::None,
        Self::Scanlines,
        Self::Glitch,
        Self::ChromaticAberration,
        Self::Bloom,
        Self::CrtCurvature,
        Self::Pixelate,
        Self::FilmGrain,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Scanlines => "Scanlines",
            Self::Glitch => "Glitch",
            Self::ChromaticAberration => "Chromatic Aberration",
            Self::Bloom => "Bloom / Glow",
            Self::CrtCurvature => "CRT Curvature",
            Self::Pixelate => "Pixelate",
            Self::FilmGrain => "Film Grain",
        }
    }

    pub fn shader_id(&self) -> u32 {
        match self {
            Self::None => 0,
            Self::Scanlines => 1,
            Self::Glitch => 2,
            Self::ChromaticAberration => 3,
            Self::Bloom => 4,
            Self::CrtCurvature => 5,
            Self::Pixelate => 6,
            Self::FilmGrain => 7,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostProcessConfig {
    pub effect: PostProcessEffect,
    pub intensity: f32,
    pub apply_to_slides: bool,
}

impl Default for PostProcessConfig {
    fn default() -> Self {
        Self {
            effect: PostProcessEffect::None,
            intensity: 0.6,
            apply_to_slides: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PostProcessFrameParams {
    pub time_secs: f32,
    pub rms: f32,
    pub bass: f32,
}

/// Computes audio-reactive shader parameters for the given timestamp and sensitivity.
pub fn frame_params_from_audio(
    track: Option<&crate::audio::AudioTrack>,
    t_secs: f32,
    total_secs: f32,
    sensitivity: f32,
) -> PostProcessFrameParams {
    let features = crate::audio::sample_audio_features(track, t_secs, total_secs);
    let sens = sensitivity.max(0.0);
    let rms = (features.rms * sens).clamp(0.0, 1.0);
    let bass_raw = (features.bands[0] + features.bands[1] + features.bands[2]) / 3.0;
    let bass = (bass_raw * sens).clamp(0.0, 1.0);
    PostProcessFrameParams {
        time_secs: t_secs,
        rms,
        bass,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShaderUniforms {
    resolution: [f32; 2],
    time: f32,
    intensity: f32,
    rms: f32,
    bass: f32,
    effect_id: u32,
    _pad: u32,
}

struct CachedTargets {
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
    input_tex: wgpu::Texture,
    output_tex: wgpu::Texture,
    output_view: wgpu::TextureView,
    staging_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

/// Offscreen `wgpu` shader post-processor operating on RGBA8 pixel buffers.
pub struct GpuPostProcessor {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    targets: Option<CachedTargets>,
}

impl GpuPostProcessor {
    /// Initializes an offscreen `wgpu` device and compiles the WGSL post-processing pipeline.
    pub fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|e| format!("No compatible wgpu adapter found: {e}"))?;

        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("diffuser_post_process_device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            }))
            .map_err(|e| format!("Failed to create wgpu device: {e}"))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post_process_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post_process.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post_process_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post_process_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("post_process_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post_process_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post_process_uniforms"),
            size: std::mem::size_of::<ShaderUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            device,
            queue,
            pipeline,
            bind_group_layout,
            sampler,
            uniform_buf,
            targets: None,
        })
    }

    fn ensure_targets(&mut self, width: u32, height: u32) -> &CachedTargets {
        let needs_recreate = self
            .targets
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height);

        if needs_recreate {
            let size = wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let input_tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("post_process_input"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let input_view = input_tex.create_view(&wgpu::TextureViewDescriptor::default());

            let output_tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("post_process_output"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let output_view = output_tex.create_view(&wgpu::TextureViewDescriptor::default());

            let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let unpadded = width * 4;
            let padded_bytes_per_row = unpadded.div_ceil(align) * align;
            let staging_size = (padded_bytes_per_row * height) as u64;

            let staging_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("post_process_staging"),
                size: staging_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });

            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("post_process_bg"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&input_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.uniform_buf.as_entire_binding(),
                    },
                ],
            });

            self.targets = Some(CachedTargets {
                width,
                height,
                padded_bytes_per_row,
                input_tex,
                output_tex,
                output_view,
                staging_buf,
                bind_group,
            });
        }

        self.targets.as_ref().expect("targets just initialized")
    }

    /// Runs the configured WGSL post-processing shader on an RGBA8 pixel buffer in-place.
    pub fn process_rgba(
        &mut self,
        rgba: &mut [u8],
        width: u32,
        height: u32,
        config: PostProcessConfig,
        params: PostProcessFrameParams,
    ) {
        if config.effect == PostProcessEffect::None || config.intensity <= 0.001 {
            return;
        }
        let expected_len = (width as usize) * (height as usize) * 4;
        if width == 0 || height == 0 || rgba.len() != expected_len {
            return;
        }

        let uniforms = ShaderUniforms {
            resolution: [width as f32, height as f32],
            time: params.time_secs,
            intensity: config.intensity.clamp(0.0, 1.0),
            rms: params.rms.clamp(0.0, 1.0),
            bass: params.bass.clamp(0.0, 1.0),
            effect_id: config.effect.shader_id(),
            _pad: 0,
        };
        self.queue
            .write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        self.ensure_targets(width, height);
        let targets = self.targets.as_ref().expect("targets initialized");

        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.input_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("post_process_encoder"),
            });

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post_process_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.output_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(&self.pipeline);
            rpass.set_bind_group(0, &targets.bind_group, &[]);
            rpass.draw(0..3, 0..1);
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.output_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &targets.staging_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(targets.padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit(Some(encoder.finish()));

        let slice = targets.staging_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());

        if let Ok(Ok(())) = rx.recv() {
            if let Ok(mapped) = slice.get_mapped_range() {
                let unpadded_row = (width * 4) as usize;
                let padded_row = targets.padded_bytes_per_row as usize;
                for y in 0..height as usize {
                    let src_start = y * padded_row;
                    let dst_start = y * unpadded_row;
                    rgba[dst_start..dst_start + unpadded_row]
                        .copy_from_slice(&mapped[src_start..src_start + unpadded_row]);
                }
            }
            targets.staging_buf.unmap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn effect_labels_and_ids_are_unique() {
        let labels: HashSet<&str> = PostProcessEffect::ALL.iter().map(|e| e.label()).collect();
        let ids: HashSet<u32> = PostProcessEffect::ALL
            .iter()
            .map(|e| e.shader_id())
            .collect();
        assert_eq!(labels.len(), PostProcessEffect::ALL.len());
        assert_eq!(ids.len(), PostProcessEffect::ALL.len());
    }

    #[test]
    fn gpu_post_processor_processes_all_effects() {
        let Ok(mut gpu) = GpuPostProcessor::new() else {
            // Skip gracefully in environments without a GPU/software wgpu adapter.
            return;
        };

        let w = 64u32;
        let h = 64u32;
        let mut base = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                base[idx] = ((x * 4) % 256) as u8;
                base[idx + 1] = ((y * 4) % 256) as u8;
                base[idx + 2] = 180;
                base[idx + 3] = 255;
            }
        }

        let params = PostProcessFrameParams {
            time_secs: 1.25,
            rms: 0.7,
            bass: 0.8,
        };

        for effect in PostProcessEffect::ALL {
            let mut buf = base.clone();
            let config = PostProcessConfig {
                effect,
                intensity: 0.85,
                apply_to_slides: false,
            };
            gpu.process_rgba(&mut buf, w, h, config, params);
            assert_eq!(buf.len(), base.len());
            if effect == PostProcessEffect::None {
                assert_eq!(buf, base);
            } else {
                assert_ne!(buf, base, "Effect {:?} should modify pixels", effect);
            }
        }
    }
}
