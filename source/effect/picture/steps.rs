//! All steps for the finished picture, in the order of the original (`PostProcessLayer.Render`
//! `0x458BF0`).

use super::{
    art::Art,
    bloom::{self, Bloom},
    edges::{Edges, Tables},
    focus::Focus,
    motion::Motion,
    numbers::Numbers,
    occlusion::{Occlusion, prepare_darken},
    painter::{Bench, Depth, Input, Painter, Plan, Shot, Step},
    treatment::{Samples, Still, Treatment},
};
use bevy::{
    camera::{CompositingSpace, NormalizedRenderTarget},
    core_pipeline::prepass::ViewPrepassTextures,
    ecs::query::QueryData,
    prelude::*,
    render::{
        camera::ExtractedCamera,
        extract_component::DynamicUniformIndex,
        render_resource::TextureView,
        renderer::{RenderAdapter, RenderDevice, ViewQuery},
        view::{ResolvedCompositingSpace, ViewDepthStencilTexture, ViewTarget},
    },
};

#[derive(Resource)]
pub struct Steps {
    occlusion: Occlusion,
    darken: BySamples,
    focus: Focus,
    motion: Motion,
    fast: Quality,
    fancy: Quality,
    edges: Edges,
    finish: Step,
    copy: Step,
    ground: BySamples,
}

/// A step for each number of samples that a pixel can have.
struct BySamples(Vec<(u32, Step)>);

impl BySamples {
    fn get(&self, msaa: Msaa) -> Option<&Step> {
        let mut all = self.0.iter();
        let (_, step) = all.find(|(samples, _)| *samples == msaa.samples())?;
        Some(step)
    }
}

/// The steps that are not the same for a "Fast" and a "Fancy" bloom.
struct Quality {
    bloom: Bloom,
    shine: Step,
    shine_and_finish: Step,
}

/// A step out of `finish.wesl`.
fn plan(name: &'static str, entry: &'static str) -> Plan {
    Plan {
        name,
        shader: "finish",
        entry,
        ..default()
    }
}

impl Quality {
    fn new(bench: &Bench, is_fast: bool) -> Self {
        let prepare = |name, entry| {
            bench.prepare(Plan {
                switches: bloom::switches(is_fast),
                reads: &[Input::Picture, Input::Stack, Input::Picture, Input::Picture],
                ..plan(name, entry)
            })
        };
        Self {
            bloom: Bloom::new(bench, is_fast),
            shine: prepare("add_bloom", "shine"),
            shine_and_finish: prepare("add_bloom_and_finish", "shine_and_finish"),
        }
    }

    fn steps(&self) -> impl Iterator<Item = &Step> {
        let own = [&self.shine, &self.shine_and_finish];
        self.bloom.steps().into_iter().chain(own)
    }
}

pub fn prepare(
    mut commands: Commands,
    bench: Bench,
    adapter: Res<RenderAdapter>,
    device: Res<RenderDevice>,
) {
    let samples = Samples::of(&adapter, &device);
    let for_each = |prepare: &dyn Fn(u32) -> Step| {
        let steps = samples.counts().map(|count| (count, prepare(count)));
        BySamples(steps.collect())
    };
    commands.insert_resource(Steps {
        occlusion: Occlusion::new(&bench),
        darken: for_each(&|samples| prepare_darken(&bench, samples)),
        focus: Focus::new(&bench),
        motion: Motion::new(&bench),
        fast: Quality::new(&bench, true),
        fancy: Quality::new(&bench, false),
        edges: Edges::new(&bench),
        finish: bench.prepare(Plan {
            reads: &[Input::Picture, Input::Stack],
            ..plan("finish_picture", "finish")
        }),
        copy: bench.prepare(plan("keep_picture", "copy")),
        ground: for_each(&|samples| {
            bench.prepare(Plan {
                samples,
                is_ground: true,
                ..plan("lay_out_picture", "copy")
            })
        }),
    });
}

impl Steps {
    /// Copies the finished picture to where other things are drawn over it.
    pub fn ground(&self, msaa: Msaa) -> Option<&Step> {
        self.ground.get(msaa)
    }

    fn are_ready(&self, painter: &Painter) -> bool {
        let own = [&self.finish, &self.copy];
        let mut all = own
            .into_iter()
            .chain(self.focus.steps())
            .chain(self.motion.steps())
            .chain(self.edges.steps())
            .chain(
                [&self.fast, &self.fancy]
                    .into_iter()
                    .flat_map(Quality::steps),
            );
        all.all(|step| painter.is_ready(step))
    }
}

/// The picture holds written colours to the end, and the interface is mixed with them. Bevy knows
/// such pictures (`CompositingSpace::Srgb`): it fills them with a written colour at first, and its last
/// pass turns them into light for the window. But it has them for flat cameras only, because its own
/// materials write light.
pub fn keep_written_colours(
    mut eyes: Query<(&mut ExtractedCamera, &mut ResolvedCompositingSpace), With<Treatment>>,
    everywhere: Res<ClearColor>,
) {
    for (mut camera, mut space) in &mut eyes {
        if let Some(NormalizedRenderTarget::Window(_)) = camera.target {
            space.0 = Some(CompositingSpace::Srgb);
        } else {
            // This one hangs in a window of the interface, which wants written colours as well. So
            // the last pass must not touch them, and only the first colour needs help.
            camera.clear_color = written(camera.clear_color, everywhere.0);
        }
    }
}

/// Bevy takes it for light and puts these numbers into the picture as they are.
fn written(color: ClearColorConfig, everywhere: Color) -> ClearColorConfig {
    let color = match color {
        ClearColorConfig::None => return color,
        ClearColorConfig::Default => everywhere,
        ClearColorConfig::Custom(color) => color,
    };
    let [red, green, blue, alpha] = color.to_srgba().to_f32_array();
    ClearColorConfig::Custom(Color::linear_rgba(red, green, blue, alpha))
}

/// A camera and what it has drawn.
#[derive(QueryData)]
pub struct Eye {
    pub target: &'static ViewTarget,
    pub depth: &'static ViewDepthStencilTexture,
    pub msaa: &'static Msaa,
    prepass: Option<&'static ViewPrepassTextures>,
    treatment: &'static Treatment,
    pub still: &'static Still,
    pub numbers: &'static DynamicUniformIndex<Numbers>,
}

impl<'a> EyeItem<'a, '_> {
    fn shot(&self) -> Option<Shot<'a>> {
        let size = self.target.main_texture().size();
        let depth = self.depth.attachment.depth_stencil_views();
        Some(Shot {
            target: self.target,
            depth: Depth {
                view: depth.depth_only_view()?,
                is_multisampled: self.msaa.samples() > 1,
            },
            camera: self.numbers.index(),
            size: UVec2::new(size.width, size.height),
        })
    }
}

/// Between the opaque things and the translucent ones.
pub fn darken_corners(view: ViewQuery<Eye>, steps: Res<Steps>, mut painter: Painter) {
    let eye = view.into_inner();
    let (Some(darken), Some(shot)) = (steps.darken.get(*eye.msaa), eye.shot()) else {
        return;
    };
    let is_ready = steps.occlusion.is_ready(&painter) && painter.is_ready(darken);
    if !eye.treatment.has_occlusion || !is_ready {
        return;
    }
    painter.time("occlusion", |painter| {
        let found = steps.occlusion.find(painter, &shot);
        let inputs = [&found.openness, &found.distances];
        let picture = shot.target.get_color_attachment();
        painter.draw_over(darken, shot.camera, &inputs, picture);
    });
}

/// The original's pictures, as soon as they are there.
struct Pictures {
    noise: TextureView,
    dirt: TextureView,
    tables: Tables,
}

impl Pictures {
    fn of(Art(art): &Art, painter: &Painter) -> Option<Self> {
        Some(Self {
            noise: painter.image(&art.noise)?,
            dirt: painter.image(&art.dirt)?,
            tables: Tables {
                areas: painter.image(&art.edge_areas)?,
                lengths: painter.image(&art.edge_lengths)?,
            },
        })
    }
}

/// Everything that comes after the last thing has been drawn into the picture.
pub fn develop(view: ViewQuery<Eye>, steps: Res<Steps>, art: Res<Art>, mut painter: Painter) {
    let eye = view.into_inner();
    let Some(shot) = eye.shot() else {
        return;
    };
    let picture = shot.target.main_texture_view();
    let art = Pictures::of(&art, &painter);
    let (Some(art), true) = (art, steps.are_ready(&painter)) else {
        // At the start of the program. A picture without all this would be far too bright.
        painter.blacken(picture);
        return;
    };
    if let Still::Shows(..) = eye.still {
        let kept = painter.canvas("kept_picture", shot.size);
        painter.draw(&steps.copy, shot.camera, &[&kept], picture);
        return;
    }
    let motion = eye
        .prepass
        .and_then(|prepass| prepass.motion_vectors_view());
    steps.develop(&mut painter, &shot, eye.treatment, motion, &art);
}

/// The last picture before a change, with the item in the hand on it.
pub fn keep(view: ViewQuery<Eye>, steps: Res<Steps>, mut painter: Painter) {
    let eye = view.into_inner();
    if let (Still::Keeps, Some(shot)) = (eye.still, eye.shot()) {
        let kept = painter.canvas("kept_picture", shot.size);
        let picture = shot.target.main_texture_view();
        painter.draw(&steps.copy, shot.camera, &[picture], &kept);
    }
}

impl Steps {
    fn develop(
        &self,
        painter: &mut Painter,
        shot: &Shot,
        treatment: &Treatment,
        motion: Option<&TextureView>,
        art: &Pictures,
    ) {
        let quality = if treatment.is_fancy {
            &self.fancy
        } else {
            &self.fast
        };
        if treatment.is_focused {
            painter.time("depth_of_field", |painter| self.focus.draw(painter, shot));
        }
        if let (true, Some(motion)) = (treatment.is_smeared, motion) {
            painter.time("motion_blur", |painter| {
                self.motion.draw(painter, shot, motion)
            });
        }
        if !treatment.shines {
            painter.replace(&self.finish, shot, &[&art.noise]);
            return;
        }
        let glow = painter.time("bloom", |painter| quality.bloom.draw(painter, shot));
        let additions = [&art.noise, &glow, &art.dirt];
        if treatment.is_smoothed {
            painter.time("smooth_edges", |painter| {
                painter.replace(&quality.shine, shot, &additions);
                self.edges.draw(painter, shot, &art.tables);
                painter.replace(&self.finish, shot, &[&art.noise]);
            });
        } else {
            painter.time("finish_picture", |painter| {
                painter.replace(&quality.shine_and_finish, shot, &additions);
            });
        }
    }
}
