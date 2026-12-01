//! The title's camera and normals for the stand-in:
//! `VICTORY_AMBIENT_CAMERA=title` and `VICTORY_AMBIENT_NORMALS=title`.
//!
//! The stand-in makes its view-space points from depth with a guessed near
//! plane and field of view (0.1 and a `tan_y` of 0.45), and a surface's
//! direction from the depth around it (`facing`): one flat direction a
//! triangle, so a curved mesh in shade shows its faces.
//!
//! The resolve (`Role::Resolve`) is given the camera in a constant buffer at
//! [`CAMERA`]: at [`ROTATION_AT`] a 4x4 whose 3x3 block's columns are the
//! camera's axes in the world (x right, y up, z back: it looks down -z; the
//! world's z is up), at [`PROJECTION_AT`] its projection, taking points as
//! rows, w = -z, depth reversed. The resolve also writes this frame's normals,
//! two channels of 8 bits at [`NORMALS`]: a world direction in octahedral form.
//!
//! - `VICTORY_AMBIENT_CAMERA=title` (default on Wine; `0` or `off` disables):
//!   at each dispatch of the resolve a pass (`camera`) reads that constant
//!   buffer on the card, checks it (rotation within 1e-2, `tan_y` in 0.05..2,
//!   near in 0.001..10) and leaves the near plane, `tan_y`, and world-to-view
//!   rotation in `cells`; otherwise falls back cleanly to the guesses.
//! - `VICTORY_AMBIENT_NORMALS=title` (default on Wine with camera; `0`/`off`
//!   disables, `2..=32` uses depth-span smoothing): `raise` takes the surface
//!   normal from those G-buffer normals, rotated into view space and oriented
//!   towards the eye, falling back to the depth normal at edges, sky, empty
//!   texels, or angles > 75 deg from the depth normal.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

use crate::host::HostList;

/// Where the resolve's constant buffer with the camera is: root parameter
/// and place in its table, in dwords.
pub(crate) const CAMERA: (u8, u32) = (1, 216);
/// In it, in bytes: the 4x4 whose 3x3 block is the rotation, and the
/// projection.
pub(crate) const ROTATION_AT: u32 = 0;
pub(crate) const PROJECTION_AT: u32 = 64;
/// The bytes of it the camera pass reads.
pub(crate) const CAMERA_BYTES: u32 = PROJECTION_AT + 64;

/// Where the resolve writes this frame's normals (R8G8_UNORM, of the
/// depth's size).
pub(crate) const NORMALS: (u8, u32) = (1, 144);

/// Where the camera is in the stand-in's cells, in float4s: right after the
/// `SHARES` table (`2 * CELLS + 1 + 25 * CELLS`).
pub(super) const CAMERA_SLOT: u64 = 2 * super::CELLS + 1 + 25 * super::CELLS;
/// Its places: near plane, `tan_y`, 1 if taken; the rotation's three rows;
/// the counts (taken, fallen back).
pub(super) const CAMERA_SLOTS: u64 = 5;

/// What the passes take of the title.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Title {
    /// The camera from the resolve's constant buffer.
    pub(crate) camera: bool,
    /// `raise`'s directions from the resolve's normals (with the camera).
    pub(crate) normals: bool,
}

/// `VICTORY_AMBIENT_CAMERA`, parsed; `None`: not one of its forms.
fn parse_camera(set: &str) -> Option<bool> {
    match set.trim() {
        "" | "0" | "off" => Some(false),
        "title" | "1" => Some(true),
        _ => None,
    }
}

/// `VICTORY_AMBIENT_NORMALS=title` (numeric values `2..=32` select depth-span
/// smoothing in `super::normal_span`).
fn parse_normals(set: &str) -> bool {
    set.trim() == "title"
}

/// Both switches as set: on Wine both default to `title` (`0` or `off`
/// cleanly restores guessed camera / depth normals); normals require camera.
pub(crate) fn wanted() -> Title {
    static SET: OnceLock<Title> = OnceLock::new();
    *SET.get_or_init(|| {
        let wine = crate::switch::on_wine_runtime();
        let cam_set = std::env::var("VICTORY_AMBIENT_CAMERA")
            .unwrap_or_else(|_| if wine { "title".to_owned() } else { String::new() });
        let camera = parse_camera(&cam_set).unwrap_or_else(|| {
            tracing::warn!(
                value = %cam_set,
                "VICTORY_AMBIENT_CAMERA is none of unset, 0, off, title: the stand-in keeps its guessed camera"
            );
            false
        });
        let norm_set = std::env::var("VICTORY_AMBIENT_NORMALS")
            .unwrap_or_else(|_| if wine && camera { "title".to_owned() } else { String::new() });
        let normals = parse_normals(&norm_set);
        if normals && !camera {
            tracing::warn!(
                "VICTORY_AMBIENT_NORMALS=title needs VICTORY_AMBIENT_CAMERA=title (the rotation into the view): \
                 the stand-in keeps the depth's directions"
            );
        }
        Title { camera, normals: normals && camera }
    })
}

/// The defines every pass is made with for `title`.
pub(super) fn defines(title: Title) -> String {
    if !title.camera {
        return String::new();
    }
    format!(
        "#define TITLE_CAMERA\n#define CAMERA_ROTATION {}\n#define CAMERA_PROJECTION {}\n#define CAMERA_ROWS {}\n",
        ROTATION_AT / 16,
        PROJECTION_AT / 16,
        CAMERA_BYTES / 16
    )
}

/// `raise`'s define for the normals, before [`defines`].
pub(super) const NORMALS_DEFINE: &str = "#define TITLE_NORMALS\n";

/// What of the title a dispatch of the resolve gives the passes, as views in
/// the heap the list has set: the camera's constant buffer and its normals.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct TitleViews {
    pub(crate) camera: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
    pub(crate) normals: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
}

/// Whether the view at [`NORMALS`] is what the normals pass reads: a 2D
/// R8G8_UNORM texture (or a typeless one seen as that, `view_format`; 0: the
/// resource's own) of the depth's size.
pub(crate) fn normals_fit(desc: &D3D12_RESOURCE_DESC, view_format: u32, depth: [u32; 2]) -> bool {
    const TYPELESS: u32 = 48;
    const UNORM: u32 = 49;
    let resource = desc.Format.0 as u32;
    let seen = if view_format != 0 { view_format } else { resource };
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && (desc.Width, desc.Height) == (u64::from(depth[0]), depth[1])
        && matches!(resource, TYPELESS | UNORM)
        && seen == UNORM
}

/// Whether the card loads R8G8_UNORM through an unordered view (how the
/// normals pass reads the resolve's normals, in the state the resolve left
/// them).
pub(super) fn loads_r8g8(device: &ID3D12Device) -> bool {
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8_UNORM;
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: DXGI_FORMAT_R8G8_UNORM, ..Default::default() };
    // SAFETY: the query writes the structure of the given size.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
    };
    asked.is_ok() && support.Support2.contains(D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD)
}

/// Once each, what a dispatch of the resolve found of the title's views.
pub(crate) fn note_views(views: &TitleViews, title: Title) {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    static NORMALS_BOUND: AtomicBool = AtomicBool::new(false);
    static NO_NORMALS: AtomicBool = AtomicBool::new(false);
    static NO_CAMERA: AtomicBool = AtomicBool::new(false);
    if views.camera.is_none() && !NO_CAMERA.swap(true, Relaxed) {
        tracing::warn!(
            at = ?CAMERA,
            "ambient camera: the resolve has no constant buffer of {CAMERA_BYTES} bytes or more there in a table made \
             afresh; the guesses for this dispatch, counted as a fall back (said once)"
        );
    }
    if title.normals {
        if views.normals.is_some() {
            if !NORMALS_BOUND.swap(true, Relaxed) {
                tracing::info!(at = ?NORMALS, "ambient: raise takes the resolve's own normals (VICTORY_AMBIENT_NORMALS=title)");
            }
        } else if !NO_NORMALS.swap(true, Relaxed) {
            tracing::warn!(
                at = ?NORMALS,
                "ambient normals: no R8G8_UNORM unordered view of the depth's size there; the depth's directions for \
                 this dispatch (said once)"
            );
        }
    }
}

/// What the lines have said of the camera's counts.
#[derive(Debug)]
struct Tally {
    taken_said: bool,
    fell_said: bool,
    fell_at_line: f32,
    line_at: Option<Instant>,
}

/// A line [`Tally::read`] has to say.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Said {
    Taken { near: f32, tan_y: f32, taken: f32, fell: f32 },
    FellBack { taken: f32, fell: f32 },
    Counts { taken: f32, fell: f32 },
}

const LINES: Duration = Duration::from_secs(10);

impl Tally {
    const fn new() -> Self {
        Self { taken_said: false, fell_said: false, fell_at_line: 0.0, line_at: None }
    }

    fn read(&mut self, slots: &[[f32; 4]; CAMERA_SLOTS as usize], now: Instant) -> Vec<Said> {
        let [taken, fell] = [slots[4][0], slots[4][1]];
        let mut said = Vec::new();
        if !self.taken_said && taken > 0.0 && slots[0][2] == 1.0 {
            self.taken_said = true;
            said.push(Said::Taken { near: slots[0][0], tan_y: slots[0][1], taken, fell });
        }
        if !self.fell_said && fell > 0.0 {
            self.fell_said = true;
            (self.fell_at_line, self.line_at) = (fell, Some(now));
            said.push(Said::FellBack { taken, fell });
        } else if fell > self.fell_at_line && self.line_at.is_none_or(|at| now.saturating_duration_since(at) >= LINES) {
            (self.fell_at_line, self.line_at) = (fell, Some(now));
            said.push(Said::Counts { taken, fell });
        }
        said
    }
}

/// The read-back the camera's places are copied into, mapped for good.
struct Back {
    buffer: ID3D12Resource,
    data: usize,
}
// SAFETY: D3D12 objects are free-threaded; the mapping is read only.
unsafe impl Send for Back {}
// SAFETY: as above.
unsafe impl Sync for Back {}

impl Back {
    fn new() -> Option<Self> {
        let buffer = crate::host::host()?.read_back_buffer(CAMERA_SLOTS * 16)?;
        let mut data = std::ptr::null_mut();
        // SAFETY: a read-back buffer of ours, mapped once and never unmapped.
        unsafe { buffer.Map(0, None, Some(&mut data)) }.ok()?;
        Some(Self { buffer, data: data as usize })
    }

    fn read(&self) -> [[f32; 4]; CAMERA_SLOTS as usize] {
        // SAFETY: the mapping holds the camera's places; the card writes it
        // with whole aligned words.
        unsafe { std::ptr::read_volatile(self.data as *const [[f32; 4]; CAMERA_SLOTS as usize]) }
    }
}

/// After the resolve's passes in `list`, once a second with the camera on:
/// reports camera validation counts and schedules the next small copy-back.
pub(super) fn note(list: &HostList, cells: &ID3D12Resource) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    static TALLY: Mutex<Tally> = Mutex::new(Tally::new());
    static BACK: OnceLock<Option<Back>> = OnceLock::new();
    let now = Instant::now();
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(1)) {
            return;
        }
        *last = Some(now);
    }
    let Some(back) = BACK.get_or_init(Back::new).as_ref() else {
        return;
    };
    let said = TALLY.lock().unwrap_or_else(|e| e.into_inner()).read(&back.read(), now);
    for line in said {
        match line {
            Said::Taken { near, tan_y, taken, fell } => tracing::info!(
                near,
                tan_y,
                taken,
                fell,
                "ambient: the stand-in takes the title's camera from the resolve's constant buffer \
                 (VICTORY_AMBIENT_CAMERA=title)"
            ),
            Said::FellBack { taken, fell } => tracing::warn!(
                taken,
                fell,
                "ambient camera: a dispatch of the resolve gave no camera that passed the check; the guesses (near 0.1, \
                 tan_y 0.45) for it, counted (said once; the counts every ten seconds while they grow)"
            ),
            Said::Counts { taken, fell } => {
                tracing::info!(taken, fell, "ambient camera: dispatches of the resolve that gave the camera and that fell back")
            }
        }
    }
    let unordered = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let source = D3D12_RESOURCE_STATE_COPY_SOURCE;
    // SAFETY: an open list; our buffers, the cells in the unordered state the
    // passes promoted them to and left them in; the read-back lives for good.
    unsafe {
        list.list.ResourceBarrier(&[crate::host::transition(cells, unordered, source)]);
        list.list.CopyBufferRegion(&back.buffer, 0, cells, CAMERA_SLOT * 16, CAMERA_SLOTS * 16);
        list.list.ResourceBarrier(&[crate::host::transition(cells, source, unordered)]);
    }
    list.keep(&back.buffer);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_and_normal_parsing() {
        assert_eq!(parse_camera(""), Some(false));
        assert_eq!(parse_camera("0"), Some(false));
        assert_eq!(parse_camera("off"), Some(false));
        assert_eq!(parse_camera("title"), Some(true));
        assert_eq!(parse_camera("1"), Some(true));
        assert_eq!(parse_camera("bogus"), None);
        assert!(parse_normals("title"));
        assert!(!parse_normals("4"));
        assert!(!parse_normals("0"));
    }

    #[test]
    fn normals_fit_checks_format_and_size() {
        let mut desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 1280,
            Height: 720,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(48), // R8G8_TYPELESS
            ..Default::default()
        };
        assert!(normals_fit(&desc, 49, [1280, 720]));
        assert!(!normals_fit(&desc, 0, [1280, 720]));
        assert!(!normals_fit(&desc, 49, [640, 360]));
        desc.Format.0 = 49; // R8G8_UNORM
        assert!(normals_fit(&desc, 0, [1280, 720]));
        assert!(!normals_fit(&desc, 50, [1280, 720]));
    }
}
