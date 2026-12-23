//! Smooth edges for the pictures of the menu, of the flight over a map and of the win screen
//! (`PostProcessLayer.antialiasingMode` 2, quality "High"). The samples of the setting "Anti
//! Aliasing" come on top of that, as for every other picture.

use super::painter::{Bench, Input, Painter, Plan, Shot, Step};
use bevy::{prelude::*, render::render_resource::TextureView};

pub struct Edges {
    find_edges: Step,
    find_shares: Step,
    mix_neighbours: Step,
}

/// The two tables that come with the method.
pub struct Tables {
    pub areas: TextureView,
    pub lengths: TextureView,
}

impl Edges {
    pub fn new(bench: &Bench) -> Self {
        let plan = |name, entry, reads| Plan {
            name,
            shader: "edges",
            entry,
            reads,
            ..default()
        };
        const PICTURE: Input = Input::Picture;
        Self {
            find_edges: bench.prepare(plan("find_edges", "find_edges", &[PICTURE])),
            find_shares: bench.prepare(plan("find_shares", "find_shares", &[PICTURE; 3])),
            mix_neighbours: bench.prepare(plan("mix_edges", "mix_neighbours", &[PICTURE; 2])),
        }
    }

    pub fn steps(&self) -> [&Step; 3] {
        [&self.find_edges, &self.find_shares, &self.mix_neighbours]
    }

    pub fn draw(&self, painter: &mut Painter, shot: &Shot, tables: &Tables) {
        let edges = painter.canvas("edges", shot.size);
        let shares = painter.canvas("shares_of_neighbours", shot.size);
        let picture = shot.target.main_texture_view();
        painter.draw(&self.find_edges, shot.camera, &[picture], &edges);
        let inputs = [&edges, &tables.areas, &tables.lengths];
        painter.draw(&self.find_shares, shot.camera, &inputs, &shares);
        let picture = shot.target.post_process_write();
        let inputs = [picture.source, &shares];
        painter.draw(
            &self.mix_neighbours,
            shot.camera,
            &inputs,
            picture.destination,
        );
    }
}
