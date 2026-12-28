//! How the tabs of the menu share the room there is for them. From Classic's `overlay/menu_ui.rs`.

pub(in crate::panels) struct TabSlot {
    pub(in crate::panels) index: usize,
    pub(in crate::panels) x0: f32,
    pub(in crate::panels) x1: f32,
    pub(in crate::panels) label: String,
}

pub(in crate::panels) struct TabBarLayout {
    pub(in crate::panels) font_px: u32,
    pub(in crate::panels) pad_x: f32,
    pub(in crate::panels) items: Vec<TabSlot>,
    pub(in crate::panels) viewport_x0: f32,
    pub(in crate::panels) viewport_x1: f32,
    pub(in crate::panels) can_scroll_left: bool,
    pub(in crate::panels) can_scroll_right: bool,
}

/// Computes the top tab-bar layout in the exact fallback order:
/// the usual letters; smaller ones; names cut off with `...`; and last the bar moves so that the open one is seen whole.
///
/// `signs`: there is one before each name. Many tabs have none, so that their names stay whole.
///
/// Coordinates in the returned [`TabSlot`]s are relative to `0.0..available_w`.
pub(in crate::panels) fn layout_tab_bar<M, E>(
    labels: &[&str],
    active_idx: usize,
    available_w: f32,
    s: f32,
    signs: bool,
    measure: M,
    elide: E,
) -> TabBarLayout
where
    M: Fn(&str, u32, bool) -> u32,
    E: Fn(&str, u32, u32, bool) -> String,
{
    let n = labels.len();
    let font_normal = (14.5 * s).round().max(9.0) as u32;
    let font_small = (12.0 * s).round().max(8.0) as u32;
    if n == 0 || available_w <= 1.0 {
        return TabBarLayout {
            font_px: font_normal,
            pad_x: 18.0 * s,
            items: Vec::new(),
            viewport_x0: 0.0,
            viewport_x1: available_w.max(0.0),
            can_scroll_left: false,
            can_scroll_right: false,
        };
    }

    let active_idx = active_idx.min(n - 1);
    let icon_slot_w = if signs { 20.0 * s } else { 0.0 };

    // Stage 1: Default font, comfortable padding.
    let pad_normal = 18.0 * s;
    let gap_normal = 8.0 * s;
    let min_comfort_w = 132.0 * s;
    let chrome_normal = icon_slot_w + 2.0 * pad_normal;
    let widths_normal: Vec<f32> = labels
        .iter()
        .enumerate()
        .map(|(i, lbl)| (measure(lbl, font_normal, i == active_idx) as f32 + chrome_normal).max(min_comfort_w))
        .collect();
    let total_normal: f32 = widths_normal.iter().sum::<f32>() + (n - 1) as f32 * gap_normal;
    if total_normal <= available_w {
        let mut x = (available_w - total_normal) * 0.5;
        let items = labels
            .iter()
            .enumerate()
            .map(|(i, &lbl)| {
                let x0 = x;
                let x1 = x0 + widths_normal[i];
                x = x1 + gap_normal;
                TabSlot {
                    index: i,
                    x0,
                    x1,
                    label: lbl.to_owned(),
                }
            })
            .collect();
        return TabBarLayout {
            font_px: font_normal,
            pad_x: pad_normal,
            items,
            viewport_x0: 0.0,
            viewport_x1: available_w,
            can_scroll_left: false,
            can_scroll_right: false,
        };
    }

    // Stage 2: Shrink the font a step, tighter padding.
    let pad_small = if signs { 12.0 } else { 7.0 } * s;
    let gap_small = 6.0 * s;
    let min_small_w = if signs { 92.0 } else { 52.0 } * s;
    let chrome_small = icon_slot_w + 2.0 * pad_small;
    let text_widths_small: Vec<f32> = labels
        .iter()
        .enumerate()
        .map(|(i, lbl)| measure(lbl, font_small, i == active_idx) as f32)
        .collect();
    let widths_small: Vec<f32> = text_widths_small
        .iter()
        .map(|&tw| (tw + chrome_small).max(min_small_w))
        .collect();
    let total_small: f32 = widths_small.iter().sum::<f32>() + (n - 1) as f32 * gap_small;
    if total_small <= available_w {
        let mut x = (available_w - total_small) * 0.5;
        let items = labels
            .iter()
            .enumerate()
            .map(|(i, &lbl)| {
                let x0 = x;
                let x1 = x0 + widths_small[i];
                x = x1 + gap_small;
                TabSlot {
                    index: i,
                    x0,
                    x1,
                    label: lbl.to_owned(),
                }
            })
            .collect();
        return TabBarLayout {
            font_px: font_small,
            pad_x: pad_small,
            items,
            viewport_x0: 0.0,
            viewport_x1: available_w,
            can_scroll_left: false,
            can_scroll_right: false,
        };
    }

    // Stage 3: Abbreviate overflowing labels with an ellipsis so all tabs fit.
    let min_elided_w = if signs { 78.0 } else { 52.0 } * s;
    let min_total = n as f32 * min_elided_w + (n - 1) as f32 * gap_small;
    if min_total <= available_w {
        let mut budget = available_w - (n - 1) as f32 * gap_small;
        let desired: Vec<f32> = text_widths_small
            .iter()
            .map(|&tw| (tw + chrome_small).max(min_elided_w))
            .collect();
        let mut alloc = vec![0.0f32; n];
        let mut fixed = vec![false; n];
        let mut remaining = n;
        loop {
            if remaining == 0 {
                break;
            }
            let share = budget / remaining as f32;
            let mut newly_fixed = false;
            for i in 0..n {
                if !fixed[i] && desired[i] <= share {
                    alloc[i] = desired[i];
                    fixed[i] = true;
                    budget -= desired[i];
                    remaining -= 1;
                    newly_fixed = true;
                }
            }
            if !newly_fixed {
                for i in 0..n {
                    if !fixed[i] {
                        alloc[i] = share;
                    }
                }
                break;
            }
        }
        let total_elided: f32 = alloc.iter().sum::<f32>() + (n - 1) as f32 * gap_small;
        let mut x = ((available_w - total_elided) * 0.5).max(0.0);
        let items = labels
            .iter()
            .enumerate()
            .map(|(i, &lbl)| {
                let w = alloc[i];
                let x0 = x;
                let x1 = x0 + w;
                x = x1 + gap_small;
                let max_text_w = (w - chrome_small).max(8.0);
                let label = if text_widths_small[i] > max_text_w + 0.5 {
                    elide(lbl, max_text_w.floor() as u32, font_small, i == active_idx)
                } else {
                    lbl.to_owned()
                };
                TabSlot {
                    index: i,
                    x0,
                    x1,
                    label,
                }
            })
            .collect();
        return TabBarLayout {
            font_px: font_small,
            pad_x: pad_small,
            items,
            viewport_x0: 0.0,
            viewport_x1: available_w,
            can_scroll_left: false,
            can_scroll_right: false,
        };
    }

    // Stage 4: Scroll the bar horizontally keeping the current tab fully visible.
    let scroll_ind_w = 18.0 * s;
    let view_w = (available_w - 2.0 * scroll_ind_w).max(min_elided_w);
    let max_single_tab_w = (view_w * 0.65).max(min_elided_w);
    let mut raw_slots = Vec::with_capacity(n);
    let mut cx = 0.0f32;
    for (i, &lbl) in labels.iter().enumerate() {
        let want = (text_widths_small[i] + chrome_small).clamp(min_elided_w, max_single_tab_w);
        let max_text_w = (want - chrome_small).max(8.0);
        let label = if text_widths_small[i] > max_text_w + 0.5 {
            elide(lbl, max_text_w.floor() as u32, font_small, i == active_idx)
        } else {
            lbl.to_owned()
        };
        let x0 = cx;
        let x1 = x0 + want;
        cx = x1 + gap_small;
        raw_slots.push(TabSlot {
            index: i,
            x0,
            x1,
            label,
        });
    }
    let content_w = raw_slots.last().map_or(0.0, |slot| slot.x1);
    let active_slot = &raw_slots[active_idx];
    let active_mid = (active_slot.x0 + active_slot.x1) * 0.5;
    let max_scroll = (content_w - view_w).max(0.0);
    let scroll_x = (active_mid - view_w * 0.5).clamp(0.0, max_scroll);
    let shift = scroll_ind_w - scroll_x;
    for slot in &mut raw_slots {
        slot.x0 += shift;
        slot.x1 += shift;
    }

    TabBarLayout {
        font_px: font_small,
        pad_x: pad_small,
        items: raw_slots,
        viewport_x0: scroll_ind_w,
        viewport_x1: available_w - scroll_ind_w,
        can_scroll_left: scroll_x > 0.5,
        can_scroll_right: scroll_x + view_w < content_w - 0.5,
    }
}
