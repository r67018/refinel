//! Lucide icon catalog shared by verifier, Studio, and all compilation targets.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

const RAW_ICON_CATALOG: &str = include_str!("../data/lucide-icons.tsv");

/// One vector path in an icon's 24x24 viewbox backed by static catalog data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconPath {
    pub d: &'static str,
    pub filled: bool,
}

/// Bundled Lucide icon metadata backed by static catalog slices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LucideIcon {
    pub name: &'static str,
    pub aliases: Box<[&'static str]>,
    pub paths: Box<[IconPath]>,
}

/// One path shape in an icon's 24x24 viewbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconShape {
    pub d: String,
    pub filled: bool,
}

/// Resolved icon entry (canonical name, searchable keywords, and vector paths).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconEntry {
    pub name: String,
    pub aliases: Vec<String>,
    pub paths: Vec<IconShape>,
}

struct IconCatalog {
    icons: Box<[LucideIcon]>,
    known_names: Box<[&'static str]>,
    alias_to_index: HashMap<&'static str, usize>,
}

fn parse_catalog(raw: &'static str) -> Result<IconCatalog, String> {
    let mut icons = Vec::new();
    let mut known_names = Vec::new();
    let mut alias_to_index = HashMap::new();
    let mut prev_name: Option<&'static str> = None;

    for (line_idx, line) in raw.lines().enumerate() {
        let line_no = line_idx + 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let name = fields
            .next()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("line {line_no}: missing icon name"))?;
        if let Some(prev) = prev_name
            && name <= prev
        {
            return Err(format!(
                "line {line_no}: icon name '{name}' is not strictly after '{prev}'"
            ));
        }
        prev_name = Some(name);

        let aliases_field = fields
            .next()
            .ok_or_else(|| format!("line {line_no}: missing aliases column for '{name}'"))?;
        let aliases: Box<[&'static str]> = if aliases_field.is_empty() {
            Box::new([])
        } else {
            let mut list = Vec::new();
            for alias in aliases_field.split(',') {
                if alias.is_empty() {
                    return Err(format!("line {line_no}: empty alias for '{name}'"));
                }
                list.push(alias);
            }
            list.into_boxed_slice()
        };

        let mut paths = Vec::new();
        for path_field in fields {
            let (filled, d) = if let Some(d) = path_field.strip_prefix("S:") {
                (false, d)
            } else if let Some(d) = path_field.strip_prefix("F:") {
                (true, d)
            } else {
                return Err(format!(
                    "line {line_no}: invalid path prefix for '{name}': '{path_field}'"
                ));
            };
            if d.is_empty() {
                return Err(format!("line {line_no}: empty path data for '{name}'"));
            }
            paths.push(IconPath { d, filled });
        }
        if paths.is_empty() {
            return Err(format!("line {line_no}: no paths for '{name}'"));
        }

        let icon_idx = icons.len();
        for &alias in &aliases {
            alias_to_index.entry(alias).or_insert(icon_idx);
        }
        known_names.push(name);
        icons.push(LucideIcon {
            name,
            aliases,
            paths: paths.into_boxed_slice(),
        });
    }

    if icons.is_empty() {
        return Err("icon catalog is empty".to_string());
    }

    Ok(IconCatalog {
        icons: icons.into_boxed_slice(),
        known_names: known_names.into_boxed_slice(),
        alias_to_index,
    })
}

static CATALOG: LazyLock<IconCatalog> = LazyLock::new(|| {
    parse_catalog(RAW_ICON_CATALOG).expect("embedded lucide-icons.tsv must be valid")
});

static DEFAULT_SEARCH_ICONS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let icons = &CATALOG.icons;
    let mut seen = HashSet::with_capacity(icons.len());
    let mut out = Vec::with_capacity(icons.len());
    for &name in PRIORITY_ICONS {
        if let Some(canonical) = canonical_icon_name(name)
            && seen.insert(canonical)
        {
            out.push(canonical);
        }
    }
    for icon in icons.iter() {
        if seen.insert(icon.name) {
            out.push(icon.name);
        }
    }
    out
});

/// Normalizes `:icon/name`, `icon/name`, or plain `name` to a lowercase icon slug.
pub fn normalize_icon_name(raw: &str) -> &str {
    let trimmed = raw.trim().trim_start_matches(':');
    trimmed.strip_prefix("icon/").unwrap_or(trimmed)
}

/// Looks up bundled Lucide icon metadata by canonical name or alias without heap allocation.
pub fn lookup_lucide_icon(name: &str) -> Option<&'static LucideIcon> {
    let clean = normalize_icon_name(name);
    if clean.is_empty() {
        return None;
    }
    let catalog = &*CATALOG;
    if let Ok(idx) = catalog.icons.binary_search_by(|icon| icon.name.cmp(clean)) {
        return Some(&catalog.icons[idx]);
    }
    let &idx = catalog.alias_to_index.get(clean)?;
    Some(&catalog.icons[idx])
}

/// Returns the canonical Lucide icon name for `name` or any of its aliases.
pub fn canonical_icon_name(name: &str) -> Option<&'static str> {
    lookup_lucide_icon(name).map(|icon| icon.name)
}

/// Returns true when `name` or an alias resolves to a bundled Lucide icon.
pub fn is_known_icon(name: &str) -> bool {
    canonical_icon_name(name).is_some()
}

/// Returns the full catalog of bundled icon names.
pub fn known_icons() -> &'static [&'static str] {
    &CATALOG.known_names
}

/// Looks up icon geometry by canonical name or alias.
pub fn lookup_icon(name: &str) -> Option<IconEntry> {
    let icon = lookup_lucide_icon(name)?;
    Some(IconEntry {
        name: icon.name.to_string(),
        aliases: icon.aliases.iter().map(|a| (*a).to_string()).collect(),
        paths: icon
            .paths
            .iter()
            .map(|p| IconShape {
                d: p.d.to_string(),
                filled: p.filled,
            })
            .collect(),
    })
}

/// Curated common icons shown first when the search query is empty.
const PRIORITY_ICONS: &[&str] = &[
    "house",
    "heart",
    "star",
    "search",
    "settings",
    "user",
    "bell",
    "mail",
    "calendar",
    "camera",
    "image",
    "download",
    "upload",
    "link",
    "lock",
    "eye",
    "clock",
    "play",
    "pause",
    "trash",
    "plus",
    "check",
    "x",
    "square-pen",
    "copy",
    "arrow-right",
    "arrow-left",
    "share",
    "refresh-cw",
    "sparkles",
    "info",
    "bookmark",
    "folder",
    "file",
    "menu",
    "chevron-right",
    "chevron-down",
    "chevron-left",
    "chevron-up",
    "sun",
    "moon",
    "cloud",
    "wifi",
    "battery",
];

fn japanese_terms(name: &str) -> &'static [&'static str] {
    match name {
        "house" => &["家", "ホーム"],
        "heart" => &["ハート", "いいね", "お気に入り"],
        "star" => &["星", "お気に入り", "評価"],
        "search" => &["検索", "虫眼鏡", "探す"],
        "settings" => &["設定", "歯車", "構成"],
        "user" => &["ユーザー", "人", "アカウント", "プロフィール"],
        "users" => &["ユーザー", "人", "グループ", "チーム"],
        "bell" => &["通知", "ベル", "お知らせ"],
        "mail" => &["メール", "封筒", "メッセージ"],
        "calendar" => &["カレンダー", "予定", "日付"],
        "camera" => &["カメラ", "写真"],
        "image" => &["画像", "写真", "ピクチャ"],
        "download" => &["ダウンロード", "保存", "下"],
        "upload" => &["アップロード", "送信", "上"],
        "link" => &["リンク", "つながり"],
        "lock" => &["ロック", "鍵", "セキュリティ"],
        "eye" => &["目", "表示", "プレビュー"],
        "clock" => &["時計", "時間", "履歴"],
        "play" => &["再生", "プレイ", "開始"],
        "pause" => &["一時停止", "ポーズ"],
        "trash" => &["ゴミ箱", "削除", "消す"],
        "plus" => &["追加", "プラス", "新規"],
        "check" => &["チェック", "完了", "確認"],
        "x" => &["閉じる", "バツ", "キャンセル", "削除"],
        "square-pen" => &["編集", "ペン", "書く"],
        "copy" => &["コピー", "複製"],
        "arrow-right" => &["矢印", "右", "進む", "次"],
        "arrow-left" => &["矢印", "左", "戻る", "前"],
        "share" => &["共有", "シェア", "送る"],
        "refresh-cw" => &["更新", "再読み込み", "リフレッシュ"],
        "sparkles" => &["きらめき", "AI", "魔法", "新機能"],
        "info" => &["情報", "詳細", "案内"],
        "bookmark" => &["ブックマーク", "保存", "しおり"],
        "folder" => &["フォルダ", "ディレクトリ"],
        "file" => &["ファイル", "書類"],
        "menu" => &["メニュー", "三本線"],
        "sun" => &["太陽", "ライト", "明るい"],
        "moon" => &["月", "ダーク", "夜"],
        "cloud" => &["雲", "クラウド"],
        "wifi" => &["Wi-Fi", "無線", "通信"],
        "battery" => &["バッテリー", "電池"],
        "message-circle" => &["チャット", "メッセージ", "会話"],
        "send" => &["送信", "送る"],
        "shopping-cart" => &["カート", "買い物", "ショッピング"],
        "credit-card" => &["カード", "支払い", "決済"],
        "gift" => &["ギフト", "プレゼント", "贈り物"],
        "trophy" => &["トロフィー", "優勝", "達成"],
        "flag" => &["旗", "フラグ"],
        "map-pin" => &["場所", "位置", "ピン"],
        "phone" => &["電話", "通話"],
        "smile" => &["笑顔", "嬉しい", "顔"],
        _ => &[],
    }
}

/// Filters the icon catalog by a search query matching canonical names, aliases, and Japanese labels.
pub fn search_icons(query: &str) -> Vec<&'static str> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return DEFAULT_SEARCH_ICONS.clone();
    }
    let q = trimmed.to_lowercase();
    let tokens: Vec<&str> = q.split_whitespace().collect();
    CATALOG
        .icons
        .iter()
        .filter(|icon| {
            tokens.iter().all(|token| {
                icon.name.contains(token)
                    || icon.aliases.iter().any(|alias| alias.contains(token))
                    || japanese_terms(icon.name)
                        .iter()
                        .any(|ja| ja.to_lowercase().contains(token))
            })
        })
        .map(|icon| icon.name)
        .collect()
}

fn parse_float_prefix(s: &str, pos: &mut usize) -> Option<f32> {
    let bytes = s.as_bytes();
    while *pos < bytes.len() && matches!(bytes[*pos], b' ' | b'\t' | b'\r' | b'\n' | b',') {
        *pos += 1;
    }
    let start = *pos;
    if *pos < bytes.len() && matches!(bytes[*pos], b'+' | b'-') {
        *pos += 1;
    }
    let mut seen_dot = false;
    while *pos < bytes.len() {
        let b = bytes[*pos];
        if b.is_ascii_digit() {
            *pos += 1;
        } else if b == b'.' && !seen_dot {
            seen_dot = true;
            *pos += 1;
        } else if (b == b'e' || b == b'E') && *pos > start {
            *pos += 1;
            if *pos < bytes.len() && matches!(bytes[*pos], b'+' | b'-') {
                *pos += 1;
            }
        } else {
            break;
        }
    }
    if start == *pos {
        return None;
    }
    s[start..*pos].parse::<f32>().ok()
}

/// Expands an SVG path `d` string into absolute `M`, `L`, `C`, and `Z` commands.
pub fn expand_icon_path(d: &str) -> Vec<Vec<f32>> {
    let bytes = d.as_bytes();
    let mut pos = 0usize;
    let mut cmd: Option<u8> = None;
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut last_cmd = 0u8;
    let mut out: Vec<Vec<f32>> = Vec::new();
    let skip_ws = |pos: &mut usize| {
        while *pos < bytes.len() && matches!(bytes[*pos], b' ' | b'\t' | b'\r' | b'\n' | b',') {
            *pos += 1;
        }
    };
    let is_num_start = |b: u8| b.is_ascii_digit() || b == b'+' || b == b'-' || b == b'.';
    loop {
        skip_ws(&mut pos);
        if pos >= bytes.len() {
            break;
        }
        let b = bytes[pos];
        if b.is_ascii_alphabetic() {
            cmd = Some(b);
            pos += 1;
            if b == b'Z' || b == b'z' {
                out.push(vec![b'Z' as f32]);
                cx = sx;
                cy = sy;
                last_ctrl = None;
                last_cmd = b;
                continue;
            }
        }
        let Some(c) = cmd else { break };
        let up = c.to_ascii_uppercase();
        let rel = c.is_ascii_lowercase();
        skip_ws(&mut pos);
        if pos >= bytes.len() || !is_num_start(bytes[pos]) {
            continue;
        }
        let n = |pos: &mut usize| -> Option<f32> { parse_float_prefix(d, pos) };
        if up == b'M' {
            let Some(mut x) = n(&mut pos) else { break };
            let Some(mut y) = n(&mut pos) else { break };
            if rel {
                x += cx;
                y += cy;
            }
            out.push(vec![b'M' as f32, x, y]);
            sx = x;
            sy = y;
            cx = x;
            cy = y;
            last_ctrl = None;
            cmd = Some(if rel { b'l' } else { b'L' });
        } else if up == b'L' {
            let Some(mut x) = n(&mut pos) else { break };
            let Some(mut y) = n(&mut pos) else { break };
            if rel {
                x += cx;
                y += cy;
            }
            out.push(vec![b'L' as f32, x, y]);
            cx = x;
            cy = y;
            last_ctrl = None;
        } else if up == b'H' {
            let Some(mut x) = n(&mut pos) else { break };
            if rel {
                x += cx;
            }
            out.push(vec![b'L' as f32, x, cy]);
            cx = x;
            last_ctrl = None;
        } else if up == b'V' {
            let Some(mut y) = n(&mut pos) else { break };
            if rel {
                y += cy;
            }
            out.push(vec![b'L' as f32, cx, y]);
            cy = y;
            last_ctrl = None;
        } else if up == b'C' {
            let (Some(mut x1), Some(mut y1), Some(mut x2), Some(mut y2), Some(mut x), Some(mut y)) = (
                n(&mut pos),
                n(&mut pos),
                n(&mut pos),
                n(&mut pos),
                n(&mut pos),
                n(&mut pos),
            ) else {
                break;
            };
            if rel {
                x1 += cx;
                y1 += cy;
                x2 += cx;
                y2 += cy;
                x += cx;
                y += cy;
            }
            out.push(vec![b'C' as f32, x1, y1, x2, y2, x, y]);
            last_ctrl = Some((x2, y2));
            cx = x;
            cy = y;
        } else if up == b'S' {
            let (Some(mut x2), Some(mut y2), Some(mut x), Some(mut y)) =
                (n(&mut pos), n(&mut pos), n(&mut pos), n(&mut pos))
            else {
                break;
            };
            if rel {
                x2 += cx;
                y2 += cy;
                x += cx;
                y += cy;
            }
            let (x1, y1) = if matches!(last_cmd, b'C' | b'c' | b'S' | b's') {
                last_ctrl
                    .map(|(lx, ly)| (2.0 * cx - lx, 2.0 * cy - ly))
                    .unwrap_or((cx, cy))
            } else {
                (cx, cy)
            };
            out.push(vec![b'C' as f32, x1, y1, x2, y2, x, y]);
            last_ctrl = Some((x2, y2));
            cx = x;
            cy = y;
        } else if up == b'Q' {
            let (Some(mut x1), Some(mut y1), Some(mut x), Some(mut y)) =
                (n(&mut pos), n(&mut pos), n(&mut pos), n(&mut pos))
            else {
                break;
            };
            if rel {
                x1 += cx;
                y1 += cy;
                x += cx;
                y += cy;
            }
            let c1x = cx + 2.0 / 3.0 * (x1 - cx);
            let c1y = cy + 2.0 / 3.0 * (y1 - cy);
            let c2x = x + 2.0 / 3.0 * (x1 - x);
            let c2y = y + 2.0 / 3.0 * (y1 - y);
            out.push(vec![b'C' as f32, c1x, c1y, c2x, c2y, x, y]);
            last_ctrl = Some((x1, y1));
            cx = x;
            cy = y;
        } else if up == b'T' {
            let (Some(mut x), Some(mut y)) = (n(&mut pos), n(&mut pos)) else {
                break;
            };
            if rel {
                x += cx;
                y += cy;
            }
            let (x1, y1) = if matches!(last_cmd, b'Q' | b'q' | b'T' | b't') {
                last_ctrl
                    .map(|(lx, ly)| (2.0 * cx - lx, 2.0 * cy - ly))
                    .unwrap_or((cx, cy))
            } else {
                (cx, cy)
            };
            let c1x = cx + 2.0 / 3.0 * (x1 - cx);
            let c1y = cy + 2.0 / 3.0 * (y1 - cy);
            let c2x = x + 2.0 / 3.0 * (x1 - x);
            let c2y = y + 2.0 / 3.0 * (y1 - y);
            out.push(vec![b'C' as f32, c1x, c1y, c2x, c2y, x, y]);
            last_ctrl = Some((x1, y1));
            cx = x;
            cy = y;
        } else if up == b'A' {
            // Arcs are fully converted to cubic segments in the generated catalog.
            break;
        } else {
            break;
        }
        last_cmd = cmd.unwrap_or(b'M');
        if up == b'M' {
            last_cmd = if rel { b'l' } else { b'L' };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_large_and_resolves_legacy_aliases() {
        assert_eq!(known_icons().len(), 1848);
        assert_eq!(canonical_icon_name(":icon/copy"), Some("copy"));
        assert_eq!(canonical_icon_name("edit"), Some("square-pen"));
        assert_eq!(canonical_icon_name("close"), Some("x"));
        assert_eq!(canonical_icon_name("home"), Some("house"));
        assert_eq!(canonical_icon_name("refresh"), Some("refresh-cw"));
        assert!(lookup_icon("heart").is_some());
    }

    #[test]
    fn search_matches_names_and_aliases() {
        let home = search_icons("home");
        assert!(home.contains(&"house"));
        let heart = search_icons("heart");
        assert!(heart.contains(&"heart"));
        assert!(search_icons("zzzz-not-real").is_empty());
    }

    #[test]
    fn expands_common_icon_paths() {
        let entry = lookup_icon("house").expect("house icon");
        assert!(!entry.paths.is_empty());
        let expanded = expand_icon_path(&entry.paths[0].d);
        assert!(
            expanded
                .iter()
                .any(|cmd| cmd[0] == b'C' as f32 || cmd[0] == b'L' as f32)
        );
    }

    #[test]
    fn lookup_lucide_icon_and_canonical_match_all_icons_and_aliases() {
        let icons = &CATALOG.icons;
        for icon in icons.iter() {
            assert_eq!(
                lookup_lucide_icon(icon.name).map(|i| i.name),
                Some(icon.name)
            );
            assert_eq!(canonical_icon_name(icon.name), Some(icon.name));
            assert!(!icon.paths.is_empty());
            for path in icon.paths.iter() {
                assert!(
                    !expand_icon_path(path.d).is_empty(),
                    "expected non-empty expanded path for '{}'",
                    icon.name
                );
            }
            for &alias in icon.aliases.iter() {
                let expected = icons
                    .iter()
                    .find(|cand| cand.name == alias)
                    .or_else(|| icons.iter().find(|cand| cand.aliases.contains(&alias)))
                    .map(|cand| cand.name);
                assert_eq!(canonical_icon_name(alias), expected);
                assert_eq!(lookup_lucide_icon(alias).map(|i| i.name), expected);
            }
        }
        let defaults = search_icons("");
        assert_eq!(defaults.len(), icons.len());
        let unique: HashSet<&str> = defaults.iter().copied().collect();
        assert_eq!(unique.len(), defaults.len());
        for (idx, &name) in PRIORITY_ICONS.iter().enumerate() {
            assert_eq!(defaults[idx], canonical_icon_name(name).unwrap());
        }
    }

    #[test]
    fn parser_rejects_malformed_catalog_inputs() {
        assert!(parse_catalog("").is_err());
        assert!(parse_catalog("b\t\tS:M0 0 L1 1\na\t\tS:M0 0 L1 1\n").is_err());
        assert!(parse_catalog("a\t\tX:M0 0 L1 1\n").is_err());
        assert!(parse_catalog("a\t\tS:\n").is_err());
        assert!(parse_catalog("a\t\n").is_err());
        assert!(parse_catalog("a\tfoo,,bar\tS:M0 0 L1 1\n").is_err());
    }
}
