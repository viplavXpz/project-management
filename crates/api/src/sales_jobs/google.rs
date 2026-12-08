//! Sales jobs of lane-owned work (kinds `<lane>.<name>`). Empty in Wave 0; the lane adds its
//! handlers, and its recurring jobs (see `super::Periodic`), here.

use super::{Handler, Periodic};

pub fn handlers() -> Vec<(&'static str, Handler)> {
    Vec::new()
}

pub fn periodic() -> Vec<Periodic> {
    Vec::new()
}
