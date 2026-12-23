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
    core_pipeline::prepass::ViewPrepassTextures,
    ecs::query::QueryData,
    prelude::*,
    render::{
        camera::ExtractedCamera,
        extract_component::DynamicUniformIndex,
        render_resource::TextureView,
        renderer::{RenderAdapter, RenderDevice, ViewQuery},
        view::{ViewDepthStencilTexture, ViewTarget},
    },
};

#[derive(Resource)]
pub struct Steps {
    occlusion: Occlusion,
    /// For each number of samples that a pixel can have.
    darken: Vec<(u32, Step)>,
    write: Step,
    focus: Focus,
    motion: Motion,
    fast: Quality,
    fancy: Quality,
    edges: Edges,
    finish: Step,
    copy: Step,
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
    let darken = |samples| (samples, prepare_darken(&bench, samples));
    commands.insert_resource(Steps {
        occlusion: Occlusion::new(&bench),
        darken: Samples::of(&adapter, &device)
            .counts()
            .map(darken)
            .collect(),
        write: bench.prepare(plan("light_to_written_colours", "write")),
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
    });
}

impl Steps {
    fn are_ready(&self, painter: &Painter) -> bool {
        let own = [&self.write, &self.finish, &self.copy];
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

/// The colour behind everything else gets into the picture as light, whatever the materials write.
/// So where they write their colours as they are, it has to look like such a light.
pub fn fill_with_written_colours(
    mut eyes: Query<(&mut ExtractedCamera, &Treatment)>,
    everywhere: Res<ClearColor>,
) {
    for (mut camera, treatment) in &mut eyes {
        let color = match camera.clear_color {
            _ if treatment.holds_light => continue,
            ClearColorConfig::None => continue,
            ClearColorConfig::Default => everywhere.0,
            ClearColorConfig::Custom(color) => color,
        };
        let [red, green, blue, alpha] = color.to_srgba().to_f32_array();
        let written = Color::linear_rgba(red, green, blue, alpha);
        camera.clear_color = ClearColorConfig::Custom(written);
    }
}

/// A camera and what it has drawn.
#[derive(QueryData)]
pub struct Eye {
    target: &'static ViewTarget,
    depth: &'static ViewDepthStencilTexture,
    msaa: &'static Msaa,
    prepass: Option<&'static ViewPrepassTextures>,
    treatment: &'static Treatment,
    still: &'static Still,
    numbers: &'static DynamicUniformIndex<Numbers>,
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
    let samples = eye.msaa.samples();
    let darken = steps.darken.iter().find(|(count, _)| *count == samples);
    let (Some((_, darken)), Some(shot)) = (darken, eye.shot()) else {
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
    if let Still::Keeps = eye.still {
        // `picture` is no longer the last one.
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
        if treatment.holds_light {
            painter.time("light_to_written_colours", |painter| {
                painter.replace(&self.write, shot, &[]);
            });
        }
        if treatment.is_focused {
            painter.time("depth_of_field", |painter| self.focus.draw(painter, shot));
        }
        if let (true, Some(motion)) = (treatment.is_smeared, motion) {
            painter.time("motion_blur", |painter| {
                self.motion.draw(painter, shot, motion)
            });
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
