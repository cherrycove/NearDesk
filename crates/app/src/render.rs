use eframe::{
    egui, egui_wgpu,
    wgpu::{self, util::DeviceExt},
};
use remote_assist_codec::DecodedFrame;
use remote_assist_protocol::{ColorSpace, PixelFormat};

#[derive(Clone)]
struct Draw {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
}

impl egui_wgpu::CallbackTrait for Draw {
    fn paint(
        &self,
        _: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _: &egui_wgpu::CallbackResources,
    ) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

pub struct Video {
    draw: Draw,
    textures: [wgpu::Texture; 4],
    layout: (u32, u32, PixelFormat, ColorSpace),
}

impl Video {
    fn new(state: &egui_wgpu::RenderState, f: &DecodedFrame) -> Self {
        let d = &state.device;
        let shader = d.create_shader_module(wgpu::include_wgsl!("yuv_shader.wgsl"));
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("BT.709"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(state.target_format.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let planar = f.pixel_format == PixelFormat::Yuv444;
        let params = [
            u32::from(planar),
            u32::from(f.color_space == ColorSpace::Bt709Full),
            u32::from(state.target_format.is_srgb()),
            0,
        ];
        let uniform = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // Bind 1x1 placeholders for unused planes to share one pipeline.
        let textures = std::array::from_fn(|i| {
            let (width, height) = match i {
                0 => (f.width, f.height),
                1 if !planar => (f.width / 2, f.height / 2),
                2 | 3 if planar => (f.width, f.height),
                _ => (1, 1),
            };
            d.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: if i == 1 {
                    wgpu::TextureFormat::Rg8Unorm
                } else {
                    wgpu::TextureFormat::R8Unorm
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        let views = textures
            .each_ref()
            .map(|t| t.create_view(&Default::default()));
        let entries: [wgpu::BindGroupEntry; 6] = std::array::from_fn(|i| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: match i {
                4 => wgpu::BindingResource::Sampler(&sampler),
                5 => uniform.as_entire_binding(),
                _ => wgpu::BindingResource::TextureView(&views[i]),
            },
        });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Self {
            textures,
            draw: Draw { pipeline, group },
            layout: (f.width, f.height, f.pixel_format, f.color_space),
        }
    }

    pub fn upload(slot: &mut Option<Self>, state: &egui_wgpu::RenderState, f: &DecodedFrame) {
        if slot
            .as_ref()
            .is_none_or(|v| v.layout != (f.width, f.height, f.pixel_format, f.color_space))
        {
            *slot = Some(Self::new(state, f));
        }
        if let Some(v) = slot {
            for (texture, bytes) in
                v.textures
                    .iter()
                    .zip([&f.y_plane, &f.uv_plane, &f.u_plane, &f.v_plane])
            {
                if bytes.is_empty() {
                    continue;
                }
                state.queue.write_texture(
                    texture.as_image_copy(),
                    bytes,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(f.width),
                        rows_per_image: None,
                    },
                    texture.size(),
                );
            }
        }
    }

    pub fn paint(&self, ui: &egui::Ui) -> egui::Rect {
        let rect = crate::input_map::fit_video_rect(
            ui.available_rect_before_wrap(),
            self.layout.0,
            self.layout.1,
        );
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            self.draw.clone(),
        ));
        rect
    }
}
