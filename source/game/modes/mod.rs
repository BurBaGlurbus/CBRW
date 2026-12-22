//! Pluggable Crab Game minigame mode implementations:
//! - `stepping_stones` — Glass Bridge (`level5` Glass Jump & `level45` Small Glass Jump)
//! - `lights_out`      — Dorm Blackout Brawl (`level2` Dorm)
//! - `bomb_tag`        — Ticking Bomb Pass (`level14`, `level18`, `level24`, `level33`, `level56`, `level68`)
//! - `lava_rise`       — Floor is Lava (`level47` Lava climb, `level62` Lanky Lava, `level30` Lava Run)

pub mod bomb_tag;
pub mod lava_rise;
pub mod lights_out;
pub mod stepping_stones;
