//! The colours, the one place for all of them: Classic's (`crates/xiaohu-gpu/src/overlay.rs`, `menu_ui.rs`), as red, green, blue and, where there
//! are four, how much it covers. Nothing else in the engine says a colour of its own for what it draws over the picture.

// ---- Grounds ---------------------------------------------------------------------------------------------------------------------------
/// Behind everything that is opaque.
pub(in crate::panels) const GROUND: [u8; 4] = [14, 18, 26, 255];
/// The fps line's and the notices' box, from above to below.
pub(in crate::panels) const CARD_TOP: [u8; 4] = [20, 25, 36, 255];
pub(in crate::panels) const CARD_BOTTOM: [u8; 4] = [11, 15, 23, 255];
/// The panel of figures.
pub(in crate::panels) const PANEL_TOP: [u8; 4] = [18, 22, 32, 255];
pub(in crate::panels) const PANEL_BOTTOM: [u8; 4] = [11, 14, 21, 255];
/// The box a value stands in: of the row picked, and of the others.
pub(in crate::panels) const WELL: [u8; 4] = [17, 21, 31, 220];
pub(in crate::panels) const WELL_QUIET: [u8; 4] = [14, 18, 28, 218];
/// A key's cap, and a button.
pub(in crate::panels) const KEYCAP: [u8; 4] = [26, 32, 48, 232];
pub(in crate::panels) const PILL: [u8; 4] = [22, 26, 39, 232];
/// What a row does, below the list.
pub(in crate::panels) const INFO: [u8; 4] = [15, 19, 30, 232];
pub(in crate::panels) const INFO_AMBER: [u8; 4] = [44, 32, 14, 232];
/// Behind the tabs.
pub(in crate::panels) const TROUGH: [u8; 4] = [9, 12, 20, 155];

/// The menu's box: its ground, the light at its upper left, its edge below and above, and its shadow.
pub(in crate::panels) const SHELL: [u8; 4] = [16, 19, 30, 238];
pub(in crate::panels) const SHELL_LIGHT: [u8; 3] = [36, 30, 28];
pub(in crate::panels) const SHELL_EDGE: [u8; 4] = [54, 62, 84, 200];
pub(in crate::panels) const SHELL_EDGE_WARM: [u8; 4] = [212, 160, 62, 240];
pub(in crate::panels) const SHADOW: [u8; 4] = [4, 6, 12, 92];

// ---- Edges and lines -------------------------------------------------------------------------------------------------------------------
pub(in crate::panels) const EDGE: [u8; 4] = [62, 74, 96, 235];
pub(in crate::panels) const EDGE_RIGHT: [u8; 4] = [72, 84, 108, 240];
pub(in crate::panels) const EDGE_WELL: [u8; 4] = [44, 52, 72, 220];
pub(in crate::panels) const EDGE_KEYCAP: [u8; 4] = [62, 72, 96, 225];
pub(in crate::panels) const EDGE_PILL: [u8; 4] = [56, 66, 88, 220];
pub(in crate::panels) const EDGE_INFO: [u8; 4] = [48, 57, 78, 220];
pub(in crate::panels) const RULE: [u8; 4] = [56, 66, 86, 175];
pub(in crate::panels) const RULE_AMBER: [u8; 4] = [126, 92, 42, 185];
pub(in crate::panels) const RULE_HEAD: [u8; 4] = [52, 60, 80, 175];
pub(in crate::panels) const RULE_ROW: [u8; 4] = [44, 52, 70, 68];
/// Between the frame rate and the one with generated frames.
pub(in crate::panels) const SEPARATOR: [u8; 4] = [76, 90, 114, 215];
/// Along the top of the panel of figures.
pub(in crate::panels) const CARD_CAP: [u8; 4] = [186, 134, 52, 230];
/// Light that falls in from the orange line (as strong as it is far).
pub(in crate::panels) const SHEEN: [u8; 4] = [245, 168, 36, 255];
pub(in crate::panels) const SHEEN_TOP: [u8; 4] = [252, 188, 56, 255];

/// Where what there is for the game ends.
pub(in crate::panels) const MARK: [u8; 4] = [252, 214, 112, 255];

// ---- Orange and gold -------------------------------------------------------------------------------------------------------------------
/// The line on the left of every box, from above to below.
pub(in crate::panels) const BAR_TOP: [u8; 4] = [255, 200, 68, 255];
pub(in crate::panels) const BAR_BOTTOM: [u8; 4] = [238, 150, 14, 255];
pub(in crate::panels) const PANEL_BAR_TOP: [u8; 4] = [255, 198, 66, 255];
pub(in crate::panels) const PANEL_BAR_BOTTOM: [u8; 4] = [226, 142, 22, 255];
pub(in crate::panels) const AMBER: [u8; 4] = [248, 178, 46, 255];
pub(in crate::panels) const AMBER_ICON: [u8; 4] = [252, 198, 72, 255];
pub(in crate::panels) const CHEVRON: [u8; 4] = [238, 186, 68, 255];
pub(in crate::panels) const CHEVRON_HINT: [u8; 4] = [238, 186, 68, 250];
pub(in crate::panels) const CHEVRON_FAR: [u8; 4] = [238, 186, 68, 240];
pub(in crate::panels) const CHEVRON_QUIET: [u8; 4] = [204, 154, 58, 235];
/// The row picked: its edge, its ground from left to right, its box's edge.
pub(in crate::panels) const PICKED_EDGE: [u8; 4] = [214, 158, 56, 245];
pub(in crate::panels) const PICKED_LEFT: [u8; 4] = [86, 61, 18, 134];
pub(in crate::panels) const PICKED_RIGHT: [u8; 4] = [56, 41, 15, 118];
pub(in crate::panels) const PICKED_WELL: [u8; 4] = [230, 176, 62, 248];
/// A button that is asked for once more, and one that is picked.
pub(in crate::panels) const BUTTON: [u8; 4] = [96, 58, 14, 228];
pub(in crate::panels) const BUTTON_PICKED: [u8; 4] = [30, 26, 22, 225];
pub(in crate::panels) const BUTTON_EDGE: [u8; 4] = [232, 178, 62, 250];
pub(in crate::panels) const BUTTON_EDGE_QUIET: [u8; 4] = [142, 108, 46, 220];
/// The tab that is open, from above to below, its edge, its cap and the line under it.
pub(in crate::panels) const TAB_TOP: [u8; 4] = [94, 68, 22, 232];
pub(in crate::panels) const TAB_BOTTOM: [u8; 4] = [26, 25, 32, 245];
pub(in crate::panels) const TAB_EDGE: [u8; 4] = [236, 180, 62, 250];
pub(in crate::panels) const TAB_CAP: [u8; 4] = [252, 206, 86, 240];
pub(in crate::panels) const TAB_LINE: [u8; 4] = [246, 194, 68, 255];
pub(in crate::panels) const TAB_ICON: [u8; 4] = [248, 202, 82, 255];
/// The scroll bar's.
pub(in crate::panels) const THUMB: [u8; 4] = [224, 166, 54, 245];
/// The emblem's wings.
pub(in crate::panels) const EMBLEM_HIGH: [u8; 4] = [255, 218, 104, 255];
pub(in crate::panels) const EMBLEM_MIDDLE: [u8; 4] = [250, 176, 34, 255];
pub(in crate::panels) const EMBLEM_DEEP: [u8; 4] = [234, 138, 18, 255];
pub(in crate::panels) const EMBLEM_GLOW: [u8; 4] = [248, 174, 36, 92];

// ---- The other tabs --------------------------------------------------------------------------------------------------------------------
pub(in crate::panels) const TAB_QUIET_TOP: [u8; 4] = [23, 29, 44, 195];
pub(in crate::panels) const TAB_QUIET_BOTTOM: [u8; 4] = [16, 20, 32, 185];
pub(in crate::panels) const TAB_QUIET_EDGE: [u8; 4] = [58, 68, 92, 180];
pub(in crate::panels) const TAB_QUIET_ICON: [u8; 4] = [144, 156, 180, 220];
pub(in crate::panels) const TAB_BASE: [u8; 4] = [74, 84, 108, 220];
/// The keys at both ends of the tabs.
pub(in crate::panels) const HINT: [u8; 4] = [24, 30, 46, 238];
pub(in crate::panels) const HINT_EDGE: [u8; 4] = [124, 102, 58, 228];
/// Of the scroll bar.
pub(in crate::panels) const TRACK: [u8; 4] = [30, 36, 52, 145];

// ---- Switches --------------------------------------------------------------------------------------------------------------------------
pub(in crate::panels) const ON_GLOW: [u8; 4] = [36, 224, 118, 48];
pub(in crate::panels) const ON_LEFT: [u8; 4] = [26, 184, 96, 255];
pub(in crate::panels) const ON_RIGHT: [u8; 4] = [62, 232, 136, 255];
pub(in crate::panels) const ON_EDGE: [u8; 4] = [116, 248, 174, 215];
pub(in crate::panels) const ON_SHADE: [u8; 4] = [12, 54, 28, 110];
pub(in crate::panels) const ON_KNOB: [u8; 4] = [252, 254, 255, 255];
pub(in crate::panels) const OFF_GROUND: [u8; 4] = [42, 50, 68, 240];
pub(in crate::panels) const OFF_EDGE: [u8; 4] = [70, 82, 106, 215];
pub(in crate::panels) const OFF_SHADE: [u8; 4] = [10, 13, 20, 115];
pub(in crate::panels) const OFF_KNOB: [u8; 4] = [224, 232, 244, 255];
/// The small one that is only a sign.
pub(in crate::panels) const MINI_GROUND: [u8; 4] = [38, 46, 64, 235];
pub(in crate::panels) const MINI_EDGE: [u8; 4] = [78, 90, 114, 210];
pub(in crate::panels) const MINI_KNOB: [u8; 4] = [238, 244, 252, 255];

// ---- Words -----------------------------------------------------------------------------------------------------------------------------
/// The frame rate.
pub(in crate::panels) const WHITE: [u8; 3] = [252, 254, 255];
pub(in crate::panels) const TEXT: [u8; 3] = [224, 232, 244];
/// A label beside a value.
pub(in crate::panels) const QUIET: [u8; 3] = [146, 158, 180];
pub(in crate::panels) const VALUE: [u8; 3] = [255, 204, 72];
pub(in crate::panels) const WARN: [u8; 3] = [248, 162, 58];
/// What works at once; how many pictures there are with the generated ones.
pub(in crate::panels) const LIVE: [u8; 3] = [72, 228, 134];
pub(in crate::panels) const RED: [u8; 3] = [255, 88, 88];
/// "FG:", and its number.
pub(in crate::panels) const FG: [u8; 3] = [246, 174, 42];
pub(in crate::panels) const FG_VALUE: [u8; 3] = [255, 214, 88];
/// The first words of a notice, and the others.
pub(in crate::panels) const HEADING: [u8; 3] = [255, 204, 78];
pub(in crate::panels) const NOTICE: [u8; 3] = [244, 247, 252];
pub(in crate::panels) const NOTICE_ALONE: [u8; 3] = [255, 208, 92];
pub(in crate::panels) const TROPHY_NAME: [u8; 3] = [248, 250, 254];
pub(in crate::panels) const TROPHY_ABOUT: [u8; 3] = [176, 188, 208];
/// XIAOHU, the strokes behind it, and what it is.
pub(in crate::panels) const BRAND: [u8; 3] = [242, 191, 74];
pub(in crate::panels) const STROKES: [u8; 3] = [108, 118, 140];
pub(in crate::panels) const TITLE: [u8; 3] = [236, 241, 249];
/// A key, and what it does.
pub(in crate::panels) const KEY: [u8; 3] = [236, 242, 250];
pub(in crate::panels) const KEY_DOES: [u8; 3] = [152, 162, 184];
pub(in crate::panels) const SECTION: [u8; 3] = [232, 176, 62];
/// A row's name: as it is, picked, and its value in both.
pub(in crate::panels) const LABEL: [u8; 3] = [222, 229, 240];
pub(in crate::panels) const LABEL_PICKED: [u8; 3] = [248, 206, 94];
pub(in crate::panels) const CHOICE: [u8; 3] = [222, 228, 238];
pub(in crate::panels) const CHOICE_PICKED: [u8; 3] = [248, 206, 92];
pub(in crate::panels) const ON: [u8; 3] = [62, 224, 138];
pub(in crate::panels) const OFF: [u8; 3] = [170, 180, 198];
pub(in crate::panels) const ACTION: [u8; 3] = [238, 188, 74];
pub(in crate::panels) const ACTION_AGAIN: [u8; 3] = [255, 228, 128];
pub(in crate::panels) const COUNTER: [u8; 3] = [236, 184, 68];
pub(in crate::panels) const ABOUT: [u8; 3] = [218, 226, 240];
pub(in crate::panels) const ABOUT_AMBER: [u8; 3] = [248, 208, 102];
pub(in crate::panels) const STRIP: [u8; 3] = [158, 168, 190];
/// A row that does nothing as the others stand.
pub(in crate::panels) const DIM: [u8; 3] = [118, 128, 150];
pub(in crate::panels) const HINT_TEXT: [u8; 3] = [244, 234, 206];
pub(in crate::panels) const TAB_TEXT: [u8; 3] = [254, 242, 204];
pub(in crate::panels) const TAB_QUIET_TEXT: [u8; 3] = [188, 198, 218];

// ---- Signs -----------------------------------------------------------------------------------------------------------------------------
pub(in crate::panels) const ICON: [u8; 4] = [138, 150, 174, 230];
pub(in crate::panels) const ICON_PICKED: [u8; 4] = [246, 198, 78, 255];
pub(in crate::panels) const ICON_INFO: [u8; 4] = [234, 178, 60, 255];

// ---- The three metals of a trophy: light, dark, gleam ----------------------------------------------------------------------------------
pub(in crate::panels) const BRONZE_LIGHT: [u8; 3] = [232, 162, 104];
pub(in crate::panels) const BRONZE_DARK: [u8; 3] = [150, 86, 44];
pub(in crate::panels) const BRONZE_GLEAM: [u8; 3] = [255, 214, 176];
pub(in crate::panels) const SILVER_LIGHT: [u8; 3] = [232, 238, 247];
pub(in crate::panels) const SILVER_DARK: [u8; 3] = [136, 149, 173];
pub(in crate::panels) const SILVER_GLEAM: [u8; 3] = [255, 255, 255];
pub(in crate::panels) const GOLD_LIGHT: [u8; 3] = [255, 214, 92];
pub(in crate::panels) const GOLD_DARK: [u8; 3] = [222, 142, 18];
pub(in crate::panels) const GOLD_GLEAM: [u8; 3] = [255, 244, 196];
pub(in crate::panels) const GOLD_GLOW: [u8; 4] = [255, 196, 64, 70];

// ---- Parts of the card's memory in the panel of figures --------------------------------------------------------------------------------
pub(in crate::panels) const POOL_FILES: [u8; 3] = [96, 168, 255];
pub(in crate::panels) const POOL_LATER: [u8; 3] = [168, 168, 204];
pub(in crate::panels) const POOL_DRAWN: [u8; 3] = [255, 168, 66];
pub(in crate::panels) const POOL_BUFFERS: [u8; 3] = [190, 134, 255];
pub(in crate::panels) const POOL_RAYS: [u8; 3] = [92, 224, 184];
pub(in crate::panels) const POOL_UPSCALER: [u8; 3] = [248, 120, 152];
pub(in crate::panels) const POOL_SCREEN: [u8; 3] = [126, 208, 240];
pub(in crate::panels) const POOL_FREE: [u8; 3] = [112, 132, 162];
pub(in crate::panels) const POOL_OTHER: [u8; 3] = [136, 140, 150];
pub(in crate::panels) const POOL_UNNAMED: [u8; 3] = [84, 92, 110];
