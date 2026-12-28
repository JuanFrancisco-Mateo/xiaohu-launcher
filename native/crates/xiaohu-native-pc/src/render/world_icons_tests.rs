use super::super::generate::tests::view_with;
use super::super::testgpu::Gpu;
use super::*;

const SIZE: [u32; 2] = [1920, 1080];
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const STILL: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

/// An interface with round marks of 48 texels, their middles at these places, and what is always there: a map, a line of letters.
pub(in super::super) fn interface(marks: &[[u32; 2]]) -> Vec<u32> {
    let mut all = vec![0u32; (SIZE[0] * SIZE[1]) as usize];
    let mut put = |x: u32, y: u32, texel: [u8; 4]| all[(y * SIZE[0] + x) as usize] = u32::from_le_bytes(texel);
    for (x, y) in (40..340).flat_map(|x| (860..1040).map(move |y| (x, y))) {
        put(x, y, if (x + y / 2) % 47 < 5 { [200, 200, 210, 230] } else { [40, 60, 70, 150] });
    }
    for (x, y) in (800..1100).flat_map(|x| (1000..1020).map(move |y| (x, y))) {
        if x % 11 < 6 {
            put(x, y, [255; 4]);
        }
    }
    for (at, (x, y)) in marks.iter().flat_map(|at| (0..48).flat_map(|x| (0..48).map(move |y| (x, y))).map(move |p| (at, p))) {
        put(at[0] - 24 + x, at[1] - 24 + y, marks::texel(x, y, 48));
    }
    all
}

/// These texels go into a texture of the interface's size, which is at home.
pub(in super::super) fn fill(gpu: &Gpu, texture: &ID3D12Resource, texels: &[u32]) {
    use super::super::testgpu::committed;
    let bytes: Vec<u8> = texels.iter().flat_map(|v| v.to_le_bytes()).collect();
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&buffer, 0, &bytes);
    // SAFETY: an open list; a texture that is there.
    gpu.run(|list| unsafe {
        generate::turn(list, &[texture], Lie::Home, Lie::CopiedInto);
        Gpu::records_rows(list, texture, &buffer, FORMAT, SIZE, SIZE[0] * 4, true);
        generate::turn(list, &[texture], Lie::CopiedInto, Lie::Home);
    });
}

/// Looks at one interface after the other, with a camera that stands: what the last look found, in a buffer.
pub(in super::super) fn looked(gpu: &Gpu, all: &[&[[u32; 2]]]) -> ID3D12Resource {
    let mut icons = Icons { kept: Some(Kept::new(&gpu.device).unwrap()), ..Icons::default() };
    let moves = moves(&gpu.device).unwrap();
    for marks in all {
        let over = generate::texture(&gpu.device, &generate::plain(SIZE, FORMAT, D3D12_RESOURCE_FLAG_NONE)).unwrap();
        fill(gpu, &over, &interface(marks));
        let look = Look { over: &over, format: FORMAT, fit: 1.0, to_earlier: STILL, inverted: true, reset: false };
        // SAFETY: a list that has run before anything goes.
        gpu.run(|list| assert!(unsafe { icons.record(&gpu.device, list, &look, &moves) }));
    }
    moves
}

#[test]
fn an_icon_that_went_is_found_and_what_stands_is_not() {
    let Some(gpu) = Gpu::get() else { return };
    let found = |all: &[&[[u32; 2]]]| -> Vec<u32> { gpu.read_buffer(&looked(&gpu, all), 0, FOUND).chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect() };
    // One goes 40 texels to the right and 6 down, another stands.
    let words = found(&[&[[900, 500], [1500, 300]], &[[940, 506], [1500, 300]]]);
    assert_eq!((words[0], words[2]), (1, 0), "{:?}", &words[..12]);
    let edges = [4, 5, 6, 7].map(|i| words[i]);
    assert!(edges[0].abs_diff(917) <= 2 && edges[1].abs_diff(483) <= 2 && edges[2].abs_diff(962) <= 2 && edges[3].abs_diff(528) <= 2, "{edges:?}");
    assert_eq!([8, 9].map(|i| f32::from_bits(words[i])), [-40.0, -6.0]);
    // Nothing before it; and two that stand.
    assert_eq!(found(&[&[[900, 500]]])[0], 0);
    assert_eq!(found(&[&[[900, 500], [1500, 300]], &[[900, 500], [1500, 300]]])[0], 0);
    // One that is new came from nowhere.
    assert_eq!(found(&[&[[1500, 300]], &[[900, 500], [1500, 300]]])[0], 0);
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// What the one run writes down: where the marks were, what the card found of it, and a generated picture as the window has it.
#[test]
fn a_run_writes_down_where_the_marks_were_and_what_was_found() {
    use seen::{Seen, TARGET, lies};
    const HOME: (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS, D3D12_BARRIER_LAYOUT) = (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON);
    let Some(gpu) = Gpu::get() else { return };
    let folder = std::env::temp_dir().join(format!("xiaohu-native-icons-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut seen = Seen::new(folder.clone()).unwrap();
    let mut icons = Icons { kept: Some(Kept::new(&gpu.device).unwrap()), ..Icons::default() };
    let moves = moves(&gpu.device).unwrap();
    let window = generate::texture(&gpu.device, &generate::plain(SIZE, FORMAT, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)).unwrap();
    fill(&gpu, &window, &interface(&[[900, 500]]));
    let mut overs = Vec::new();
    for (follows, at) in [(false, [900, 500]), (true, [940, 506])] {
        let over = generate::texture(&gpu.device, &generate::plain(SIZE, FORMAT, D3D12_RESOURCE_FLAG_NONE)).unwrap();
        fill(&gpu, &over, &interface(&[at]));
        seen.begins(&over, SIZE, 48, &[(3, at.map(|v| v - 24))]);
        let look = Look { over: &over, format: FORMAT, fit: 1.0, to_earlier: STILL, inverted: true, reset: false };
        // SAFETY: a list that has run before anything goes.
        gpu.run(|list| unsafe {
            assert!(icons.record(&gpu.device, list, &look, &moves));
            seen.looks(&gpu.device, list, &over, &moves, follows);
            lies(list, &window, HOME, TARGET);
            seen.made(&gpu.device, list, &over, &window, 0);
            lies(list, &window, TARGET, HOME);
        });
        overs.push(over);
    }
    seen.lands();
    let said = std::fs::read_to_string(folder.join("icons.csv")).unwrap();
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!([lines[0], lines[2], lines[3]], ["frame,1,1,1920,1080,48", "frame,2,1,1920,1080,48", "mark,2,3,916,482,876,476"], "{said}");
    assert!(lines[1].starts_with("look,1,0,0,") && lines[4].starts_with("look,2,1,1,"), "{said}");
    assert!(lines[5].starts_with("piece,2,") && lines[5].ends_with(",-40,-6"), "{said}");
    // Only of the frame in which the mark went far.
    assert_eq!(lines[6..], ["made,2,0,made-2-0.png"], "{said}");
    let file = (0..100).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::read(folder.join("made-2-0.png")).ok().filter(|file| file.ends_with(b"IEND\xae\x42\x60\x82"))
    });
    assert_eq!(file.expect("the picture is written")[16..24], [0, 0, 7, 128, 0, 0, 4, 56]);
    drop(seen);
    std::fs::remove_dir_all(&folder).unwrap();
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn an_interface_is_cut_into_cells_and_a_picture_lies_so_far_on_the_way() {
    assert_eq!(grid([3840, 2160]), Some((40, [96, 54])));
    assert_eq!(grid([1920, 1080]), Some((20, [96, 54])));
    assert_eq!(grid([5160, 2160]), Some((54, [96, 40])));
    assert_eq!((grid([320, 180]), grid([16384, 2160])), (None, None));
    assert_eq!(way_back(0, 1), 0.5);
    assert_eq!([0, 1, 2].map(|i| way_back(i, 3)), [0.75, 0.5, 0.25]);
}

#[test]
fn a_far_place_is_where_the_turn_alone_takes_it() {
    let (at, moved) = ([0.0; 3], [3.0, 1.0, -2.0]);
    let [here, there] = [at, moved].map(|at| view_with(at, 0.2, 900.0, 60.0, 16.0 / 9.0));
    // The camera only went: what is as far away as it sees moves by no more than that way is at 900 metres, two of them nearer now.
    let rows = turn_rows(&generate::single(&here.to(&there)), true);
    let through = |x: f32, y: f32| rows.map(|r| r[0] * x + r[1] * y + r[2]);
    for (x, y) in [(0.0, 0.0), (0.7, -0.4)] {
        let [cx, cy, w] = through(x, y);
        let up = 1.0 / 30f32.to_radians().tan();
        let want = [(x * 900.0 - 3.0 * up * 9.0 / 16.0) / 898.0, (y * 900.0 - up) / 898.0];
        assert!((cx / w - want[0]).abs() < 1e-4 && (cy / w - want[1]).abs() < 1e-4, "{:?} for {want:?}", [cx / w, cy / w]);
    }
}

#[test]
fn a_mark_is_laid_where_the_camera_sees_it_and_only_whole() {
    assert_eq!(marks::corner([0.0, 0.0], [3840, 2160], 1.0, 64), Some([1888, 1048]));
    // An interface in the middle three quarters of a wider picture.
    assert_eq!(marks::corner([0.375, 0.0], [3840, 2160], 0.75, 64), Some([2848, 1048]));
    assert_eq!(marks::corner([0.99, 0.0], [3840, 2160], 1.0, 64), None);
    assert_eq!((marks::texel(0, 0, 48), marks::texel(24, 24, 48)), ([0; 4], [255, 0, 255, 255]));
}
