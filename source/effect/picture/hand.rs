//! The item in this player's hand, over the finished picture.
//!
//! The original has a camera of its own for it, "GunCam" (#565 of sharedassets2). It draws into the
//! picture of the main camera when that has done all its steps, and forgets before how far away
//! everything is. So the item hides the world however near that is, nothing gets dark around it,
//! it does not shine or smear, and there is no noise on it.
//!
//! A second camera would search the whole world for what it sees and need lights and textures of
//! its own. So the main camera draws the item here, too, only later than everything else.
//! [`HandMaterial`] puts it where the other camera would see it.

use super::{
    painter::{Ready, Tools},
    steps::{Eye, EyeItem, Steps},
    treatment::Still,
};
use crate::light::HandMaterial;
use bevy::{
    core_pipeline::core_3d::{AlphaMask3d, Opaque3d, Transparent3d},
    ecs::system::SystemParam,
    pbr::{
        DrawMaterial, MeshPipeline, PreparedMaterial, RenderMaterialInstances, RenderMeshInstances,
        SpecializedMaterialPipelineCache, queue_material_meshes,
    },
    prelude::*,
    render::{
        Extract, Render, RenderApp, RenderDebugFlags, RenderSystems,
        batching::gpu_preprocessing::{GpuPreprocessingMode, GpuPreprocessingSupport},
        diagnostic::RecordDiagnostics,
        erased_render_asset::ErasedRenderAssets,
        mesh::allocator::MeshAllocator,
        render_phase::{
            AddRenderCommand, BinnedPhaseItem, BinnedRenderPhasePlugin, BinnedRenderPhaseType,
            CachedRenderPipelinePhaseItem, DrawFunctionId, DrawFunctions, InputUniformIndex,
            PhaseItem, PhaseItemBatchSetKey, PhaseItemExtraIndex, ViewBinnedRenderPhases,
            ViewSortedRenderPhases,
        },
        render_resource::{
            CachedRenderPipelineId, LoadOp, Operations, RenderPassColorAttachment,
            RenderPassDepthStencilAttachment, RenderPassDescriptor, StoreOp,
        },
        renderer::{RenderContext, ViewQuery},
        sync_world::MainEntity,
        view::{ExtractedView, NoIndirectDrawing, RenderVisibleEntities, RetainedViewEntity},
    },
};
use std::ops::Range;

/// How a part of the item is drawn. What lets light through comes last.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Look {
    is_clear: bool,
    pipeline: CachedRenderPipelineId,
    draw: DrawFunctionId,
    is_indexed: bool,
}

impl PhaseItemBatchSetKey for Look {
    fn indexed(&self) -> bool {
        self.is_indexed
    }
}

/// A part of the item, when its turn has come.
pub struct Held {
    look: Look,
    part: (Entity, MainEntity),
    copies: Range<u32>,
    extra: PhaseItemExtraIndex,
}

impl PhaseItem for Held {
    fn entity(&self) -> Entity {
        self.part.0
    }

    fn main_entity(&self) -> MainEntity {
        self.part.1
    }

    fn draw_function(&self) -> DrawFunctionId {
        self.look.draw
    }

    fn batch_range(&self) -> &Range<u32> {
        &self.copies
    }

    fn batch_range_mut(&mut self) -> &mut Range<u32> {
        &mut self.copies
    }

    fn extra_index(&self) -> PhaseItemExtraIndex {
        self.extra.clone()
    }

    fn batch_range_and_extra_index_mut(&mut self) -> (&mut Range<u32>, &mut PhaseItemExtraIndex) {
        (&mut self.copies, &mut self.extra)
    }
}

impl BinnedPhaseItem for Held {
    type BatchSetKey = Look;
    /// Every part is drawn alone.
    type BinKey = ();

    fn new(
        look: Look,
        (): (),
        part: (Entity, MainEntity),
        copies: Range<u32>,
        extra: PhaseItemExtraIndex,
    ) -> Self {
        Self {
            look,
            part,
            copies,
            extra,
        }
    }
}

impl CachedRenderPipelinePhaseItem for Held {
    fn cached_pipeline(&self) -> CachedRenderPipelineId {
        self.look.pipeline
    }
}

/// All meshes that are somewhere in a hand now. Mostly there are none.
#[derive(Resource, Default)]
struct Parts(Vec<MainEntity>);

type InHand = With<MeshMaterial3d<HandMaterial>>;

fn find_parts(mut parts: ResMut<Parts>, things: Extract<Query<(Entity, &ViewVisibility), InHand>>) {
    let seen = things.iter().filter(|(_, seen)| seen.get());
    parts.0.clear();
    parts.0.extend(seen.map(|(part, _)| MainEntity::from(part)));
}

/// What Bevy knows about the parts.
#[derive(SystemParam)]
struct Stock<'w> {
    worn: Res<'w, RenderMaterialInstances>,
    materials: Res<'w, ErasedRenderAssets<PreparedMaterial>>,
    pipelines: Res<'w, SpecializedMaterialPipelineCache>,
    things: Res<'w, RenderMeshInstances>,
    shapes: Res<'w, MeshAllocator>,
    draws: Res<'w, DrawFunctions<Held>>,
}

impl Stock<'_> {
    /// Nothing, as long as the graphics card lacks something of it.
    fn look(
        &self,
        view: &RetainedViewEntity,
        part: MainEntity,
    ) -> Option<(Look, InputUniformIndex)> {
        let material = self.worn.instances.get(&part)?.asset_id;
        let material = &self.materials.get(material)?.properties;
        let thing = self.things.render_mesh_queue_data(part)?;
        let shape = self.shapes.mesh_slabs(&thing.mesh_asset_id())?;
        let look = Look {
            is_clear: !matches!(material.alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_)),
            pipeline: *self.pipelines.get(view)?.get(&part)?,
            draw: self.draws.read().get_id::<DrawMaterial>()?,
            is_indexed: shape.index_slab_id.is_some(),
        };
        Some((look, thing.current_uniform_index))
    }
}

/// What Bevy draws while the world is drawn.
#[derive(SystemParam)]
struct Usual<'w> {
    solid: ResMut<'w, ViewBinnedRenderPhases<Opaque3d>>,
    cut_out: ResMut<'w, ViewBinnedRenderPhases<AlphaMask3d>>,
    clear: ResMut<'w, ViewSortedRenderPhases<Transparent3d>>,
}

impl Usual<'_> {
    fn leave_out(&mut self, view: &RetainedViewEntity, part: MainEntity) {
        if let Some(solid) = self.solid.get_mut(view) {
            solid.remove(part);
        }
        if let Some(cut_out) = self.cut_out.get_mut(view) {
            cut_out.remove(part);
        }
        if let Some(clear) = self.clear.get_mut(view) {
            clear.remove(Entity::PLACEHOLDER, part);
        }
    }
}

type Onlooker = (
    &'static ExtractedView,
    &'static RenderVisibleEntities,
    Has<NoIndirectDrawing>,
);

/// Bevy has put the parts to everything else that a camera sees. From there they come here.
fn queue(
    views: Query<Onlooker, With<Still>>,
    parts: Res<Parts>,
    stock: Stock,
    support: Res<GpuPreprocessingSupport>,
    mut usual: Usual,
    mut held: ResMut<ViewBinnedRenderPhases<Held>>,
) {
    held.clear();
    for (view, seen, is_direct) in &views {
        let view = view.retained_view_entity;
        // As `extract_core_3d_camera_phases` of Bevy does it.
        held.prepare_for_new_frame(
            view,
            support.min(match is_direct {
                true => GpuPreprocessingMode::PreprocessingOnly,
                false => GpuPreprocessingMode::Culling,
            }),
        );
        let (Some(phase), Some(seen)) = (held.get_mut(&view), seen.get::<Mesh3d>()) else {
            continue;
        };
        for &part in &parts.0 {
            usual.leave_out(&view, part);
            if !seen.entity_pair_is_visible(Entity::PLACEHOLDER, part) {
                continue;
            }
            if let Some((look, place)) = stock.look(&view, part) {
                let part = (Entity::PLACEHOLDER, part);
                phase.add(
                    look,
                    (),
                    part,
                    place,
                    BinnedRenderPhaseType::UnbatchableMesh,
                );
            }
        }
    }
}

/// What the item is drawn on.
struct Canvas<'a> {
    ground: Option<Ready<'a>>,
    attachment: RenderPassColorAttachment<'a>,
}

impl<'a> Canvas<'a> {
    /// The items' camera has as many samples per pixel as the main camera. Afterwards a pixel is the
    /// mean of them, as they are written. The steps have only left one of them, so the finished
    /// picture is laid out again first.
    fn of(eye: &'a EyeItem, steps: &'a Steps, tools: &'a Tools) -> Option<Self> {
        let Some(samples) = eye.target.sampled_main_texture_view() else {
            return Some(Self {
                ground: None,
                attachment: eye.target.get_unsampled_color_attachment(),
            });
        };
        let picture = eye.target.main_texture_view();
        let ground = tools.ready(steps.ground(*eye.msaa)?, eye.numbers.index(), &[picture])?;
        // From here on the picture is where the samples are mixed.
        let picture = eye.target.post_process_write();
        Some(Self {
            ground: Some(ground),
            attachment: RenderPassColorAttachment {
                view: samples,
                depth_slice: None,
                resolve_target: Some(picture.destination),
                ops: Operations {
                    load: LoadOp::Clear(LinearRgba::BLACK.into()),
                    store: StoreOp::Store,
                },
            },
        })
    }
}

pub fn draw(
    world: &World,
    view: ViewQuery<(Eye, &ExtractedView)>,
    phases: Res<ViewBinnedRenderPhases<Held>>,
    steps: Res<Steps>,
    tools: Tools,
    mut context: RenderContext,
) {
    let camera = view.entity();
    let (eye, view) = view.into_inner();
    let phase = phases.get(&view.retained_view_entity);
    let Some(phase) = phase.filter(|phase| !phase.is_empty()) else {
        return;
    };
    // The item is in the kept picture already.
    if let Still::Shows(..) = eye.still {
        return;
    }
    let Some(canvas) = Canvas::of(&eye, &steps, &tools) else {
        return;
    };
    let recorder = context.diagnostic_recorder();
    let recorder = recorder.as_deref();
    let span = recorder.time_span(context.command_encoder(), "hand");
    let mut pass = context.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("hand"),
        color_attachments: &[Some(canvas.attachment)],
        // Nobody asks any more how far away the world is.
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: eye.depth.attachment.depth_stencil_views().attachment_view(),
            depth_ops: Some(Operations {
                load: LoadOp::Clear(0.0),
                store: StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        ..default()
    });
    if let Some(ground) = &canvas.ground {
        ground.draw(&mut pass);
    }
    if let Err(error) = phase.render(&mut pass, world, camera) {
        error!("The item in the hand cannot be drawn: {error:?}");
    }
    drop(pass);
    span.end(context.command_encoder());
}

pub fn install(app: &mut App) {
    let phase = BinnedRenderPhasePlugin::<Held, MeshPipeline>::new(RenderDebugFlags::default());
    app.add_plugins(phase);
    let Some(drawing) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    drawing
        .init_resource::<Parts>()
        .init_resource::<DrawFunctions<Held>>()
        .add_render_command::<Held, DrawMaterial>()
        .add_systems(ExtractSchedule, find_parts)
        .add_systems(
            Render,
            queue
                .in_set(RenderSystems::QueueMeshes)
                .after(queue_material_meshes),
        );
}
