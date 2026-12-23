//! A made-up inventory for tests, pictures and automatic runs, none of which may ask Steam
//! (`--demo-inventory <number of things>`). With 0 things Steam does not answer.

use super::super::demo::{self, COLORS};
use fps_controller::net::wardrobe::Stack;
use std::ops::Range;

pub const OPTION: &str = "--demo-inventory";

/// Everything that players can own, by the numbers of Steam: clothes, and what is in stacks.
const CLOTHES: [Range<i32>; 6] = [1..13, 200..225, 400..421, 600..613, 800..802, 900..904];
const STACKS: [(i32, u32); 8] = [
    (999, 1),
    (1000, 12),
    (1001, 3),
    (1002, 1),
    (1003, 2),
    (1005, 1),
    (1008, 5),
    (997, 137),
];
/// So many more copies have colours, and some of these glow or carry a brand.
const COPIES: usize = 40;
/// Steam's numbers are longer than 32 bits.
const FIRST_ID: u64 = 4_600_000_000;

/// The same things in every run, in an order that says nothing.
fn everything() -> Vec<Stack> {
    let mut dice = fastrand::Rng::with_seed(1);
    let clothes: Vec<i32> = CLOTHES.into_iter().flatten().collect();
    let copies: Vec<(i32, u32, String)> = (0..COPIES)
        .map(|_| (clothes[dice.usize(..clothes.len())], 1, special(&mut dice)))
        .collect();
    let plain = clothes.iter().map(|&item| (item, 1));
    let plain = plain
        .chain(STACKS)
        .map(|(item, count)| (item, count, String::new()));
    let mut things: Vec<_> = plain.chain(copies).collect();
    dice.shuffle(&mut things);
    let things = things.into_iter().zip(FIRST_ID..);
    let stacks = things.map(|((item, count, tags), id)| Stack {
        id,
        item,
        count,
        tags,
    });
    stacks.collect()
}

fn special(dice: &mut fastrand::Rng) -> String {
    let mut tags = vec![format!("color:{}", COLORS[dice.usize(..COLORS.len())])];
    if dice.u8(..3) == 0 {
        tags.push(format!("shiny:0.{}", dice.u8(1..10)));
    }
    if dice.u8(..4) == 0 {
        tags.push("brand:yike".into());
    }
    tags.join(";")
}

/// The answer to the question what belongs to the player.
pub fn answer() -> Option<Vec<Stack>> {
    let mut things = everything();
    if let Some(count) = demo::option(OPTION) {
        things.truncate(count);
    }
    (!things.is_empty()).then_some(things)
}

/// One of them.
pub fn find(id: u64) -> Option<Stack> {
    everything().into_iter().find(|stack| stack.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn everything_is_there_and_has_its_own_number() {
        let things = everything();
        let ids: HashSet<u64> = things.iter().map(|stack| stack.id).collect();
        assert_eq!(ids.len(), things.len());
        let items: HashSet<i32> = things.iter().map(|stack| stack.item).collect();
        assert_eq!(items.len(), 85);
        assert!(things.len() > 5 * super::super::shelf::TILES);
        assert_eq!(things, everything());
        for stack in &things {
            assert_eq!(find(stack.id).as_ref(), Some(stack));
        }
        assert_eq!(find(0), None);
    }
}
