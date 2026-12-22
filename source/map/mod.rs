//! Universal 67-map Crab Game loader, explorer UI, Pause Menu, and HUD.

pub mod explorer;
pub mod grass;
pub mod standard;

pub use explorer::{
    MapLavaSurface, MapPickerState, MapStandardBatch, has_cli_map_arg, install, open_map_picker,
};
