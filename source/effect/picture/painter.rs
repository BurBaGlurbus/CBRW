//! Steps that make one picture out of others, and what draws them.

use super::numbers::Numbers;
use bevy::{
    core_pipeline::{FullscreenShader, core_3d::CORE_3D_DEPTH_FORMAT},
    ecs::system::SystemParam,
    image::ToExtents,
    prelude::*,
    render::{
        diagnostic::RecordDiagnostics,
        extract_component::ComponentUniforms,
        render_asset::RenderAssets,
        render_phase::TrackedRenderPass,
        render_resource::{
            binding_types::{
                sampler, texture_2d, texture_2d_array, texture_2d_multisampled, texture_depth_2d,
                texture_depth_2d_multisampled, texture_storage_2d, texture_storage_2d_array,
                uniform_buffer,
            },
            *,
        },
        renderer::{RenderContext, RenderDevice},
        texture::{GpuImage, TextureCache},
        view::ViewTarget,
    },
    shader::ShaderDefVal,
};

/// The camera's picture is always of this kind, and so is everything that is made out of it.
pub const PICTURE_FORMAT: TextureFormat = TextureFormat::Rgba16Float;
/// For distances and the like. Every graphics card can write this one from a calculation.
const NUMBER_FORMAT: TextureFormat = TextureFormat::R32Float;

/// What a step reads, and where a calculation writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Picture,
    /// Several pictures of the same size behind each other.
    Stack,
    /// Numbers that are not mixed with those beside them.
    Numbers,
    NumbersStack,
    /// One of several samples of each pixel.
    NumbersSamples,
    /// What the camera needs in order to know which of two things is in front.
    Depth,
    DepthSamples,
    Output,
    OutputStack,
}

impl Input {
    fn layout(self) -> BindGroupLayoutEntryBuilder {
        let smooth = TextureSampleType::Float { filterable: true };
        let exact = TextureSampleType::Float { filterable: false };
        let write = StorageTextureAccess::WriteOnly;
        match self {
            Self::Picture => texture_2d(smooth),
            Self::Stack => texture_2d_array(smooth),
            Self::Numbers => texture_2d(exact),
            Self::NumbersStack => texture_2d_array(exact),
            Self::NumbersSamples => texture_2d_multisampled(exact),
            Self::Depth => texture_depth_2d(),
            Self::DepthSamples => texture_depth_2d_multisampled(),
            Self::Output => texture_storage_2d(NUMBER_FORMAT, write),
            Self::OutputStack => texture_storage_2d_array(NUMBER_FORMAT, write),
        }
    }
}

/// The camera's own record of how far away things are.
pub struct Depth<'a> {
    pub view: &'a TextureView,
    pub is_multisampled: bool,
}

/// What a camera has drawn so far.
pub struct Shot<'a> {
    pub target: &'a ViewTarget,
    pub depth: Depth<'a>,
    /// Where its numbers are.
    pub camera: u32,
    pub size: UVec2,
}

/// A step or a calculation that has not been prepared yet.
pub struct Plan {
    /// Tools that look into the graphics card show this.
    pub name: &'static str,
    /// The file in this folder, and the function in it.
    pub shader: &'static str,
    pub entry: &'static str,
    pub switches: Vec<ShaderDefVal>,
    pub reads: &'static [Input],
    /// How many samples each pixel has that it draws.
    pub samples: u32,
    /// It does not replace the picture, but is multiplied with it.
    pub multiplies: bool,
    /// Things that hide each other are drawn over it in the same pass.
    pub is_ground: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            name: "",
            shader: "",
            entry: "",
            switches: Vec::new(),
            reads: &[Input::Picture],
            samples: 1,
            multiplies: false,
            is_ground: false,
        }
    }
}

/// Alpha stays: outlines around figures are drawn with it (`source/lobby/figures/outline.rs`).
const MULTIPLY: ColorTargetState = ColorTargetState {
    format: PICTURE_FORMAT,
    blend: Some(BlendState {
        color: BlendComponent {
            src_factor: BlendFactor::Zero,
            dst_factor: BlendFactor::Src,
            operation: BlendOperation::Add,
        },
        alpha: BlendComponent::REPLACE,
    }),
    write_mask: ColorWrites::COLOR,
};

/// Whatever comes later is in front of the ground, however far away it is.
fn behind_everything() -> DepthStencilState {
    DepthStencilState {
        format: CORE_3D_DEPTH_FORMAT,
        depth_write_enabled: Some(false),
        depth_compare: Some(CompareFunction::Always),
        stencil: StencilState::default(),
        bias: DepthBiasState::default(),
    }
}

/// Makes one picture out of others. Its shader covers the whole picture.
pub struct Step {
    name: &'static str,
    layout: BindGroupLayoutDescriptor,
    pipeline: CachedRenderPipelineId,
}

/// Writes numbers wherever it likes.
pub struct Calculation {
    name: &'static str,
    layout: BindGroupLayoutDescriptor,
    pipeline: CachedComputePipelineId,
}

/// A calculation with what it reads and writes this time.
pub struct Work<'a> {
    pub calculation: &'a Calculation,
    pub inputs: Vec<&'a TextureView>,
    pub groups: UVec3,
}

/// Prepares steps when the program starts, so that the graphics card knows them behind the first
/// curtain. None of them depends on what the player sets.
#[derive(SystemParam)]
pub struct Bench<'w> {
    pipelines: Res<'w, PipelineCache>,
    triangle: Res<'w, FullscreenShader>,
    files: Res<'w, AssetServer>,
}

/// The camera's numbers and a sampler come first in every shader.
fn layout(
    plan: &Plan,
    stages: ShaderStages,
    mixing: SamplerBindingType,
) -> BindGroupLayoutDescriptor {
    let own = [uniform_buffer::<Numbers>(true), sampler(mixing)];
    let entries: Vec<BindGroupLayoutEntry> = own
        .into_iter()
        .chain(plan.reads.iter().map(|input| input.layout()))
        .zip(0..)
        .map(|(entry, place)| entry.build(place, stages))
        .collect();
    BindGroupLayoutDescriptor::new(plan.name, &entries)
}

impl Bench<'_> {
    pub fn prepare(&self, plan: Plan) -> Step {
        let layout = layout(&plan, ShaderStages::FRAGMENT, SamplerBindingType::Filtering);
        let target = if plan.multiplies {
            MULTIPLY
        } else {
            PICTURE_FORMAT.into()
        };
        let pipeline = RenderPipelineDescriptor {
            label: Some(plan.name.into()),
            layout: vec![layout.clone()],
            vertex: self.triangle.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: self.files.load(file(plan.shader)),
                shader_defs: plan.switches,
                entry_point: Some(plan.entry.into()),
                targets: vec![Some(target)],
                ..default()
            }),
            depth_stencil: plan.is_ground.then(behind_everything),
            multisample: MultisampleState {
                count: plan.samples,
                ..default()
            },
            ..default()
        };
        Step {
            name: plan.name,
            layout,
            pipeline: self.pipelines.queue_render_pipeline(pipeline),
        }
    }

    pub fn prepare_calculation(&self, plan: Plan) -> Calculation {
        let layout = layout(
            &plan,
            ShaderStages::COMPUTE,
            SamplerBindingType::NonFiltering,
        );
        let pipeline = ComputePipelineDescriptor {
            label: Some(plan.name.into()),
            layout: vec![layout.clone()],
            shader: self.files.load(file(plan.shader)),
            shader_defs: plan.switches,
            entry_point: Some(plan.entry.into()),
            ..default()
        };
        Calculation {
            name: plan.name,
            layout,
            pipeline: self.pipelines.queue_compute_pipeline(pipeline),
        }
    }
}

pub fn file(shader: &str) -> String {
    format!("embedded://CBRW/effect/picture/{shader}.wesl")
}

/// Both repeat the pixels at the edge.
#[derive(Resource)]
pub struct Samplers {
    /// Mixes neighbouring pixels.
    bilinear: Sampler,
    nearest: Sampler,
}

impl FromWorld for Samplers {
    fn from_world(world: &mut World) -> Self {
        let device = world.resource::<RenderDevice>();
        let sampler = |label, filter| {
            device.create_sampler(&SamplerDescriptor {
                label: Some(label),
                mag_filter: filter,
                min_filter: filter,
                ..default()
            })
        };
        Self {
            bilinear: sampler("bilinear", FilterMode::Linear),
            nearest: sampler("nearest", FilterMode::Nearest),
        }
    }
}

/// What all steps need.
#[derive(SystemParam)]
pub struct Tools<'w> {
    pipelines: Res<'w, PipelineCache>,
    numbers: Res<'w, ComponentUniforms<Numbers>>,
    samplers: Res<'w, Samplers>,
    device: Res<'w, RenderDevice>,
}

/// A step with what it reads this time.
pub struct Ready<'a> {
    pipeline: &'a RenderPipeline,
    group: BindGroup,
    camera: u32,
}

impl Ready<'_> {
    /// Fills the whole picture of a pass.
    pub fn draw<'a>(&'a self, pass: &mut TrackedRenderPass<'a>) {
        pass.set_render_pipeline(self.pipeline);
        pass.set_bind_group(0, &self.group, &[self.camera]);
        pass.draw(0..3, 0..1);
    }
}

impl Tools<'_> {
    /// What a shader sees: the camera's numbers, a sampler and `inputs`.
    fn bind(
        &self,
        name: &'static str,
        layout: &BindGroupLayoutDescriptor,
        sampler: &Sampler,
        inputs: &[&TextureView],
    ) -> Option<BindGroup> {
        let own = [self.numbers.uniforms().binding()?, sampler.into_binding()];
        let entries: Vec<BindGroupEntry> = own
            .into_iter()
            .chain(inputs.iter().map(|input| input.into_binding()))
            .zip(0..)
            .map(|(resource, binding)| BindGroupEntry { binding, resource })
            .collect();
        let layout = self.pipelines.get_bind_group_layout(layout);
        Some(self.device.create_bind_group(name, &layout, &entries))
    }

    /// Nothing, as long as the graphics card lacks the shader. `camera` is where its numbers are.
    pub fn ready(&self, step: &Step, camera: u32, inputs: &[&TextureView]) -> Option<Ready<'_>> {
        Some(Ready {
            pipeline: self.pipelines.get_render_pipeline(step.pipeline)?,
            group: self.bind(step.name, &step.layout, &self.samplers.bilinear, inputs)?,
            camera,
        })
    }
}

#[derive(SystemParam)]
pub struct Painter<'w, 's> {
    context: RenderContext<'w, 's>,
    tools: Tools<'w>,
    images: Res<'w, RenderAssets<GpuImage>>,
    textures: ResMut<'w, TextureCache>,
}

impl Painter<'_, '_> {
    pub fn is_ready(&self, step: &Step) -> bool {
        let pipeline = self.tools.pipelines.get_render_pipeline(step.pipeline);
        pipeline.is_some()
    }

    pub fn can_calculate(&self, calculation: &Calculation) -> bool {
        let pipelines = &self.tools.pipelines;
        pipelines
            .get_compute_pipeline(calculation.pipeline)
            .is_some()
    }

    pub fn image(&self, image: &Handle<Image>) -> Option<TextureView> {
        Some(self.images.get(image)?.texture_view.clone())
    }

    /// Somewhere to calculate this frame. More than one layer makes a stack.
    pub fn numbers(&mut self, name: &'static str, size: UVec2, layers: u32) -> TextureView {
        let descriptor = TextureDescriptor {
            label: Some(name),
            size: Extent3d {
                depth_or_array_layers: layers,
                ..size.to_extents()
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: NUMBER_FORMAT,
            usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        self.textures
            .get(&self.tools.device, descriptor)
            .default_view
    }

    pub fn canvas(&mut self, name: &'static str, size: UVec2) -> TextureView {
        self.canvases(name, size, 1).remove(0)
    }

    /// Several canvases for this frame, each half as wide and high as the one before.
    pub fn canvases(&mut self, name: &'static str, size: UVec2, count: u32) -> Vec<TextureView> {
        let descriptor = TextureDescriptor {
            label: Some(name),
            size: size.to_extents(),
            mip_level_count: count,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: PICTURE_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        let canvas = self.textures.get(&self.tools.device, descriptor);
        let view = |size| {
            canvas.texture.create_view(&TextureViewDescriptor {
                base_mip_level: size,
                mip_level_count: Some(1),
                ..default()
            })
        };
        (0..count).map(view).collect()
    }

    /// Fills all of `onto`. `camera` is where its numbers are.
    pub fn draw(&mut self, step: &Step, camera: u32, inputs: &[&TextureView], onto: &TextureView) {
        let onto = RenderPassColorAttachment {
            view: onto,
            depth_slice: None,
            resolve_target: None,
            ops: Operations::default(),
        };
        self.draw_over(step, camera, inputs, onto);
    }

    /// Like [`Self::draw`], but what is there already may stay.
    pub fn draw_over(
        &mut self,
        step: &Step,
        camera: u32,
        inputs: &[&TextureView],
        onto: RenderPassColorAttachment,
    ) {
        let Some(ready) = self.tools.ready(step, camera, inputs) else {
            return;
        };
        let mut pass = self
            .context
            .begin_tracked_render_pass(RenderPassDescriptor {
                label: Some(step.name),
                color_attachments: &[Some(onto)],
                ..default()
            });
        ready.draw(&mut pass);
    }

    /// Makes the camera's next picture out of its last one and `others`.
    pub fn replace(&mut self, step: &Step, shot: &Shot, others: &[&TextureView]) {
        let picture = shot.target.post_process_write();
        let mut inputs = vec![picture.source];
        inputs.extend(others);
        self.draw(step, shot.camera, &inputs, picture.destination);
    }

    pub fn blacken(&mut self, picture: &TextureView) {
        let black = RenderPassColorAttachment {
            view: picture,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(LinearRgba::BLACK.into()),
                store: StoreOp::Store,
            },
        };
        let encoder = self.context.command_encoder();
        encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("blacken"),
            color_attachments: &[Some(black)],
            ..default()
        });
    }

    /// One after the other: each may read what those before it have written.
    pub fn calculate(&mut self, name: &'static str, camera: u32, works: &[Work]) {
        let bind = |work: &Work| {
            let Calculation { name, layout, .. } = work.calculation;
            let nearest = &self.tools.samplers.nearest;
            self.tools.bind(name, layout, nearest, &work.inputs)
        };
        let groups: Vec<Option<BindGroup>> = works.iter().map(bind).collect();
        let encoder = self.context.command_encoder();
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some(name),
            timestamp_writes: None,
        });
        for (work, group) in works.iter().zip(&groups) {
            let id = work.calculation.pipeline;
            let pipeline = self.tools.pipelines.get_compute_pipeline(id);
            let (Some(pipeline), Some(group)) = (pipeline, group) else {
                continue;
            };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[camera]);
            pass.dispatch_workgroups(work.groups.x, work.groups.y, work.groups.z);
        }
    }

    /// The log of `--demo-crowd` says how long the graphics card needs for `work`.
    pub fn time<R>(&mut self, name: &'static str, work: impl FnOnce(&mut Self) -> R) -> R {
        let recorder = self.context.diagnostic_recorder();
        let recorder = recorder.as_deref();
        let span = recorder.time_span(self.context.command_encoder(), name);
        let result = work(self);
        span.end(self.context.command_encoder());
        result
    }
}
