//! What figures have on (`OnlinePlayerCosmetics`): the usual clothes, what the players have
//! chosen, and the colours of a team.

use super::models::{Figure, Garment, Models, Part, Place, Puppet, Shape};
use crate::{light::LitMaterial, map::paint::Coat};
use bevy::{camera::visibility::NoFrustumCulling, prelude::*};
use fps_controller::net::outfit::{Look, Worn};

/// `defaultHair`, "Jeff Hair".
const USUAL_HAIR: i32 = 1;

/// The nodes on the head that hair and hats move. The first name has two spaces.
const HAT: &str = "HatRend  (1)";
const CROWN: &str = "Crown2";
/// How much of the height of a hat lifts the crown.
const CROWN_SHARE: f32 = 0.75;

/// How far hair and hat move what is on the head.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Fit {
    hat: Vec3,
    crown: f32,
}

impl Fit {
    /// The place of a hat (`0xFB15C0`) and `GetTopOfHeadOffset` `0xFA6750`.
    fn new(hair: Option<&Garment>, hat: Option<&Garment>) -> Self {
        let top = hair.map_or(Vec3::ZERO, |hair| hair.hat_place);
        let moved = hat.filter(|hat| !hat.stays);
        Self {
            hat: moved.map_or(Vec3::ZERO, |hat| top.with_y((top.y - hat.sinks).max(0.0))),
            crown: top.y + hat.map_or(0.0, |hat| hat.height * CROWN_SHARE),
        }
    }

    /// The same for a player with these items.
    pub fn of(models: &Models, worn: &[Worn]) -> Self {
        let [hair, hat, ..] = choose(models, worn).map(|chosen| chosen.map(|(garment, _)| garment));
        Self::new(hair, hat)
    }

    /// Moves the nodes of a figure whose places are known.
    pub fn lift(&self, figure: &Figure, places: &mut [Transform]) {
        if let Some(hat) = figure.node(HAT) {
            places[hat].translation += self.hat;
        }
        if let Some(crown) = figure.node(CROWN) {
            places[crown].translation.y += self.crown;
        }
    }
}

/// What belongs to every [`Place`] of a player with these items: the usual hair or the last
/// item that fits there. The original cannot bear the numbers of items that it does not know.
fn choose<'a>(models: &'a Models, worn: &[Worn]) -> [Option<(&'a Garment, Look)>; Place::COUNT] {
    let usual = Worn {
        item: USUAL_HAIR,
        look: Look::default(),
    };
    let mut chosen = [None; Place::COUNT];
    for Worn { item, look } in [&usual].into_iter().chain(worn) {
        if let Some(garment) = models.garment(*item) {
            chosen[garment.place as usize] = Some((garment, *look));
        }
    }
    chosen
}

/// Where the materials with the colours of players are kept.
pub type Dyes = Assets<LitMaterial>;

/// A material in the colours of a player's own copy (`ApplyProperties` `0xFA6120`).
fn dyed(usual: &LitMaterial, look: Look) -> LitMaterial {
    let mut material = usual.clone();
    if let Some([red, green, blue]) = look.color {
        material.base.base_color = Color::srgb(red, green, blue);
    }
    if let Some(gloss) = look.gloss {
        material.base.perceptual_roughness = 1.0 - gloss;
    }
    if let Some([red, green, blue]) = look.glow {
        material.base.emissive = LinearRgba::rgb(red, green, blue);
    }
    material
}

/// The clothes of one figure.
pub struct Clothes {
    /// The meshes at every [`Place`].
    places: [Vec<Entity>; Place::COUNT],
    trousers: Vec<Entity>,
    /// The first material of a top that the player has chosen.
    own_top: Option<Coat>,
    pub fit: Fit,
}

impl Clothes {
    /// Dresses a skeleton like a player about whom nothing is known.
    pub fn new(models: &Models, puppet: &Puppet, commands: &mut Commands) -> Self {
        let mut wear = |name: &str| {
            let skin = models.player.skin(name);
            skin.map_or(Vec::new(), |skin| {
                models.dress(skin, puppet, commands, Part::put_on)
            })
        };
        wear("body");
        let mut places = <[Vec<Entity>; Place::COUNT]>::default();
        places[Place::Top as usize] = wear("sweater");
        places[Place::Hair as usize] = wear("hair");
        Self {
            places,
            trousers: wear("trousers"),
            own_top: None,
            fit: Fit::of(models, &[]),
        }
    }

    /// Puts on what a player has chosen (`SetCosmetics` `0xFA6900`) and everything else off.
    /// Only the top stays if there is no other one.
    pub fn change(
        &mut self,
        worn: &[Worn],
        models: &Models,
        puppet: &Puppet,
        commands: &mut Commands,
        dyes: &mut Dyes,
    ) {
        self.fit = Fit::of(models, worn);
        for (place, chosen) in choose(models, worn).into_iter().enumerate() {
            if place == Place::Top as usize && chosen.is_none() {
                continue;
            }
            for mesh in self.places[place].drain(..) {
                commands.entity(mesh).despawn();
            }
            let Some((garment, look)) = chosen else {
                continue;
            };
            // `SetTop` `0xFA74A0` does not look at the properties of a copy.
            let look = if garment.place == Place::Top {
                self.own_top = models.first_coat(garment).cloned();
                Look::default()
            } else {
                look
            };
            self.places[place] = put_on(garment, look, models, puppet, commands, dyes);
        }
    }

    /// Puts on the clothes of a team, sweater and trousers. The original only changes the
    /// texture of their first material (`GameModeTileDrive.MakeTeam` `0x11F77A0`), so other tops
    /// take it on, too.
    pub fn join(&mut self, clothes: [&Coat; 2], commands: &mut Commands, dyes: &mut Dyes) {
        let [sweater, trousers] = clothes;
        if let Some(&mesh) = self.trousers.first() {
            trousers.put_on(&mut commands.entity(mesh));
        }
        let Some(&mesh) = self.places[Place::Top as usize].first() else {
            return;
        };
        let mut mesh = commands.entity(mesh);
        let (Some(Coat::Plain(own)), Coat::Plain(team)) = (&self.own_top, sweater) else {
            return sweater.put_on(&mut mesh);
        };
        if let (Some(own), Some(team)) = (dyes.get(own), dyes.get(team)) {
            let mut material = own.clone();
            material.base.base_color_texture = team.base.base_color_texture.clone();
            mesh.insert(MeshMaterial3d(dyes.add(material)));
        }
    }
}

/// Puts everything on at once that players can wear, only for the graphics card. It is drawn
/// wherever it is.
pub fn show_all(models: &Models, puppet: &Puppet, commands: &mut Commands) {
    let paint = |part: &Part, mesh: &mut EntityCommands| {
        part.put_on(mesh);
        mesh.insert(NoFrustumCulling);
    };
    let hats = models.player.node(HAT).map(|node| puppet.nodes[node]);
    for shape in models.garments().flat_map(|garment| &garment.shapes) {
        match (shape, hats) {
            (Shape::Soft(skin), _) => {
                models.dress(skin, puppet, commands, paint);
            }
            (Shape::Stiff(parts), Some(hats)) => {
                models.hang_with(parts, commands, hats, paint);
            }
            (Shape::Stiff(_), None) => {}
        }
    }
}

/// Gives all parts of a thing their materials, one of them in the colours of this copy.
fn painter(look: Look, dyes: &mut Dyes) -> impl FnMut(&Part, &mut EntityCommands) {
    let has_dye = look.color.is_some() || look.glow.is_some();
    move |part, mesh| {
        if has_dye
            && part.is_tinted
            && let Coat::Plain(usual) = &part.coat
            && let Some(material) = dyes.get(usual).map(|usual| dyed(usual, look))
        {
            mesh.insert(MeshMaterial3d(dyes.add(material)));
        } else {
            part.put_on(mesh);
        }
    }
}

/// Shows a copy of a thing of its own (`MenuUiRecycleItemDisplay.SetMesh` `0xEB1A10`). There,
/// tops have the colours of a copy, too. The result are its meshes.
pub fn exhibit(
    Worn { item, look }: Worn,
    models: &Models,
    commands: &mut Commands,
    parent: Entity,
    dyes: &mut Dyes,
) -> Vec<Entity> {
    models.exhibit(item, look.has_brand, commands, parent, painter(look, dyes))
}

/// Puts one thing on a skeleton. The result are its meshes.
fn put_on(
    garment: &Garment,
    look: Look,
    models: &Models,
    puppet: &Puppet,
    commands: &mut Commands,
    dyes: &mut Dyes,
) -> Vec<Entity> {
    let paint = painter(look, dyes);
    match &garment.shapes[usize::from(look.has_brand)] {
        Shape::Soft(skin) => models.dress(skin, puppet, commands, paint),
        Shape::Stiff(parts) => models.player.node(HAT).map_or(Vec::new(), |node| {
            models.hang_with(parts, commands, puppet.nodes[node], paint)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::lit;

    fn garment(place: Place, hat_place: Vec3, sinks: f32, stays: bool, height: f32) -> Garment {
        Garment {
            place,
            middle: Vec3::ZERO,
            shapes: [Shape::Stiff(0..0), Shape::Stiff(0..0)],
            hat_place,
            sinks,
            stays,
            height,
        }
    }

    #[test]
    fn hats_sit_on_the_hair_and_the_crown_on_both() {
        let ponytail = garment(Place::Hair, Vec3::new(0.0, 0.4, 0.12), 0.0, false, 0.0);
        let bald = garment(Place::Hair, Vec3::ZERO, 0.0, false, 0.0);
        let fit = |hair: &Garment, hat: Option<&Garment>| Fit::new(Some(hair), hat);
        let near = |fit: Fit, hat: Vec3, crown: f32| {
            assert!(fit.hat.distance(hat) < 1e-6, "{fit:?}");
            assert!((fit.crown - crown).abs() < 1e-6, "{fit:?}");
        };
        near(fit(&ponytail, None), Vec3::ZERO, 0.4);

        let milk = garment(Place::Hat, Vec3::ZERO, 0.15, false, 1.0);
        near(
            fit(&ponytail, Some(&milk)),
            Vec3::new(0.0, 0.25, 0.12),
            1.15,
        );
        // Without hair below, a hat does not go down.
        near(fit(&bald, Some(&milk)), Vec3::ZERO, 0.75);

        let cat_ears = garment(Place::Hat, Vec3::ZERO, 0.0, true, 2.0);
        near(fit(&ponytail, Some(&cat_ears)), Vec3::ZERO, 1.9);
    }

    #[test]
    fn a_glow_is_added_to_the_colour() {
        let usual = lit(StandardMaterial {
            perceptual_roughness: 0.5,
            ..default()
        });
        let look = Look {
            color: Some([1.0, 0.0, 0.0]),
            gloss: None,
            glow: Some([0.0, 0.5, 0.0]),
            has_brand: false,
        };
        let material = dyed(&usual, look).base;
        assert_eq!(material.base_color, Color::srgb(1.0, 0.0, 0.0));
        assert_eq!(material.perceptual_roughness, 0.5);
        assert_eq!(material.emissive, LinearRgba::rgb(0.0, 0.5, 0.0));
        let usual_glow = dyed(&usual, Look::default()).base.emissive;
        assert_eq!(usual_glow, usual.base.emissive);
    }
}
