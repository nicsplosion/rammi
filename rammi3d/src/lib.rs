//! rammi3d: 3D for the rammi widgets, drawn into terminal cells. Meshes (OBJ files or built in
//! code), a turntable camera (perspective or orthographic), a software rasteriser with a
//! depth buffer, and output as braille dots (`rammi::dots`), half blocks, or real pixels for
//! kitty's graphics protocol.
//!
//! - `mesh`: `Mesh` (vertices, triangles, optional per-vertex values), OBJ loading, `cube`.
//! - `render`: `View` (angles, zoom, mode, orthographic fit) and `render` / `image` /
//!   `draw_blocks` / `rgba_scaled`.
//! - `wave`: height-field ribbons, e.g. per-core load over time.
//! - `preview`: a drawn buffer as a PPM picture, for looking at frames without a terminal.

pub mod camera;
pub mod canvas;
pub mod mesh;
pub mod preview;
pub mod render;
pub mod wave;
