//! Sales jobs of lane-owned work (kinds `<lane>.<name>`). Empty in Wave 0; the lane adds its
//! handlers here.

use super::Handler;

pub fn handlers() -> Vec<(&'static str, Handler)> {
    Vec::new()
}
