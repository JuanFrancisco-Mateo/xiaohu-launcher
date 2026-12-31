//! A generated picture's interface without the pieces that moved since the one before, and those where they were on their way
//! ([`super::super::world_icons`]). A part of [`super`]: [`Pass::draw`] goes by it for a picture that has such pieces, and draws every other as ever.
//!
//! The programs are those of `shaders/screen.hlsl` with `MOVED` set: the draw of the whole picture leaves the pieces out of the interface, and a second
//! one lays each over the picture, whole texels of the interface from where it stands in it.
use super::super::world_icons::MOVES;
use super::*;

const TEXEL: &[u8] = include_bytes!("../../shaders/screen_moved_texel.dxil");
/// The same made with `KEEPS_BLACK` ([`super::keeps_black`]); empty until somebody compiles it.
pub(super) const TEXEL_BLACK: &[u8] = include_bytes!("../../shaders/screen_moved_texel_black.dxil");
/// The same made with `GRADE=1` ([`super::grades_picture`]); empty until compiled by `build.ps1`.
pub(super) const TEXEL_GRADE: &[u8] = include_bytes!("../../shaders/screen_moved_texel_grade.dxil");
/// The same made with `UI_CRISP=1` ([`super::ui_crisp`]); empty until compiled by `build.ps1`.
pub(super) const TEXEL_CRISP: &[u8] = include_bytes!("../../shaders/screen_moved_texel_crisp.dxil");
const PIECE_CORNER: &[u8] = include_bytes!("../../shaders/screen_piece_corner.dxil");
const PIECE_TEXEL: &[u8] = include_bytes!("../../shaders/screen_piece_texel.dxil");

/// The numbers of the ordinary draw, the way back, and the size of the interface.
const NUMBERS: usize = 22;
const NUMBERS_GRADED: usize = 26;

/// The pieces of an interface that moved, for a picture between two.
#[derive(Clone, Copy)]
pub(super) struct Moved<'a> {
    /// What `world_icons.hlsl` found.
    pub(super) moves: &'a ID3D12Resource,
    /// How much of the way from where they are now back to where they were.
    pub(super) way_back: f32,
}

/// Made when there is first something to draw with it.
pub(super) struct MovedPass {
    signature: ID3D12RootSignature,
    /// For each format of a window: the whole picture, and the pieces.
    made: Vec<(DXGI_FORMAT, [ID3D12PipelineState; 2])>,
}

impl MovedPass {
    pub(super) fn new(device: &ID3D12Device, grade: bool) -> Result<MovedPass, String> {
        let count = if grade { NUMBERS_GRADED } else { NUMBERS } as u32;
        Ok(MovedPass { signature: signature(device, count, D3D12_SHADER_VISIBILITY_ALL)?, made: Vec::new() })
    }

    /// `black` / `grade` / `crisp`: as [`Pass`], always the same for one of these.
    pub(super) fn pipelines(&mut self, device: &ID3D12Device, format: DXGI_FORMAT, black: bool, grade: bool, crisp: bool) -> Result<[ID3D12PipelineState; 2], String> {
        if let Some((_, made)) = self.made.iter().find(|(of, _)| *of == format) {
            return Ok(made.clone());
        }
        let texel = if grade { TEXEL_GRADE } else if crisp { TEXEL_CRISP } else if black { TEXEL_BLACK } else { TEXEL };
        let picture = pipeline(device, &self.signature, format, CORNER, texel, false)?;
        let pieces = pipeline(device, &self.signature, format, PIECE_CORNER, PIECE_TEXEL, true)?;
        let made = [picture, pieces];
        self.made.push((format, made.clone()));
        Ok(made)
    }

    /// Draws the picture that `numbers` describe, and the pieces over it. The interface is of the size `own`.
    ///
    /// # Safety
    /// The list is open, with the views, the target, its viewport and its scissors set as [`Pass::draw`] sets them; all lives until it has run.
    pub(super) unsafe fn draw(
        &self,
        list: &ID3D12GraphicsCommandList7,
        [picture, pieces]: &[ID3D12PipelineState; 2],
        numbers: &[u32; 19],
        grade: Option<[u32; 4]>,
        own: [u32; 2],
        canvas: Canvas,
        moved: Moved,
    ) {
        let mut all = [0u32; NUMBERS_GRADED];
        all[..19].copy_from_slice(numbers);
        all[19..22].copy_from_slice(&[moved.way_back, own[0] as f32, own[1] as f32].map(f32::to_bits));
        let count = if let Some(g) = grade {
            all[22..26].copy_from_slice(&g);
            NUMBERS_GRADED as u32
        } else {
            NUMBERS as u32
        };
        // SAFETY: the caller's.
        unsafe {
            list.SetGraphicsRootSignature(&self.signature);
            list.SetGraphicsRoot32BitConstants(0, count, all.as_ptr().cast(), 0);
            list.SetGraphicsRootShaderResourceView(1, moved.moves.GetGPUVirtualAddress());
            list.SetPipelineState(picture);
            list.DrawInstanced(3, 1, 0, 0);
            // (Their places are parts of the picture's, which may have black around it.)
            let ([left, top], [width, height]) = (canvas.at.map(|n| n as f32), canvas.picture.map(|n| n as f32));
            list.RSSetViewports(&[D3D12_VIEWPORT { TopLeftX: left, TopLeftY: top, Width: width, Height: height, MaxDepth: 1.0, ..Default::default() }]);
            list.SetPipelineState(pieces);
            list.DrawInstanced(6, MOVES, 0, 0);
        }
    }
}
