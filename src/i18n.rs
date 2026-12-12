use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Japanese,
    English,
    Chinese,
}

impl Lang {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Lang::English,
            2 => Lang::Chinese,
            _ => Lang::Japanese,
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Lang::Japanese => 0,
            Lang::English  => 1,
            Lang::Chinese  => 2,
        }
    }

    pub fn sort_name(self) -> &'static str {
        match self {
            Lang::Japanese => "[名前]",
            Lang::English  => "[Name]",
            Lang::Chinese  => "[名称]",
        }
    }

    /// Windowsエクスプローラーの右クリックメニューに表示するNekoviewer起動項目のラベル
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn windows_context_menu_label(self) -> &'static str {
        match self {
            Lang::Japanese => "Nekoviewerで開く",
            Lang::English  => "Open with Nekoviewer",
            Lang::Chinese  => "用Nekoviewer打开",
        }
    }

    pub fn sort_date(self) -> &'static str {
        match self {
            Lang::Japanese => "[日付]",
            Lang::English  => "[Date]",
            Lang::Chinese  => "[日期]",
        }
    }

    pub fn sort_size(self) -> &'static str {
        match self {
            Lang::Japanese => "[サイズ]",
            Lang::English  => "[Size]",
            Lang::Chinese  => "[大小]",
        }
    }

    /// アーカイブ内の格納順ソート（作者が意図した並びの可能性）
    pub fn sort_stored(self) -> &'static str {
        match self {
            Lang::Japanese => "[格納順]",
            Lang::English  => "[Stored]",
            Lang::Chinese  => "[存储顺序]",
        }
    }

    /// 格納順ボタンのホバー説明
    pub fn sort_stored_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "アーカイブ内の格納順（作成ツールが入れた並び）",
            Lang::English  => "Order stored in the archive (as written by the creation tool)",
            Lang::Chinese  => "压缩包内的存储顺序（由创建工具写入）",
        }
    }

    /// 格納順ボタンが無効なときのホバー説明（フォルダ・単一画像には格納順が無い）
    pub fn sort_stored_unavailable_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダ・単一画像には格納順がありません",
            Lang::English  => "Folders and single images have no stored order",
            Lang::Chinese  => "文件夹和单张图片没有存储顺序",
        }
    }

    pub fn sort_natural(self) -> &'static str {
        match self {
            Lang::Japanese => "[自然数:行頭]",
            Lang::English  => "[Natural:Lead]",
            Lang::Chinese  => "[自然序:行首]",
        }
    }

    pub fn sort_natural_layer(self) -> &'static str {
        match self {
            Lang::Japanese => "[自然数:層]",
            Lang::English  => "[Natural:Layer]",
            Lang::Chinese  => "[自然序:层]",
        }
    }

    pub fn sort_natural_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "クリックで「行頭番号優先」⇔「層番号優先」を切り替え\n層番号優先: 001, 002 → 001 (2), 002 (2) → 001 (3), 002 (3) の順（末尾の (n) を層とみなす）",
            Lang::English  => "Click to toggle leading-number order <-> layer order\nLayer order: 001, 002 -> 001 (2), 002 (2) -> 001 (3), 002 (3) (a trailing (n) is the layer)",
            Lang::Chinese  => "点击在“行首编号优先”与“层编号优先”之间切换\n层编号优先：001, 002 → 001 (2), 002 (2) → 001 (3), 002 (3)（末尾的 (n) 视为层）",
        }
    }

    pub fn sort_score(self) -> &'static str {
        match self {
            Lang::Japanese => "[スコア]",
            Lang::English  => "[Score]",
            Lang::Chinese  => "[评分]",
        }
    }

    pub fn sort_visits(self) -> &'static str {
        match self {
            Lang::Japanese => "[訪問回数]",
            Lang::English  => "[Visits]",
            Lang::Chinese  => "[访问次数]",
        }
    }

    pub fn sort_pages(self) -> &'static str {
        match self {
            Lang::Japanese => "[ページ数]",
            Lang::English  => "[Pages]",
            Lang::Chinese  => "[页数]",
        }
    }

    pub fn sort_source_rating(self) -> &'static str {
        match self {
            Lang::Japanese => "[公開評価]",
            Lang::English  => "[Source Rating]",
            Lang::Chinese  => "[来源评分]",
        }
    }

    pub fn sort_asc(self) -> &'static str {
        match self {
            Lang::Japanese => "[昇順]",
            Lang::English  => "[Asc]",
            Lang::Chinese  => "[升序]",
        }
    }

    pub fn sort_desc(self) -> &'static str {
        match self {
            Lang::Japanese => "[降順]",
            Lang::English  => "[Desc]",
            Lang::Chinese  => "[降序]",
        }
    }

    pub fn card_info_off(self) -> &'static str {
        match self {
            Lang::Japanese => "情報:OFF",
            Lang::English  => "Info: Off",
            Lang::Chinese  => "信息:关",
        }
    }

    /// サムネ中央に出す、ファイルID解決中（新規・移動直後のファイルの照合待ち）の表示。
    pub fn card_verifying(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル検証中",
            Lang::English  => "Verifying file…",
            Lang::Chinese  => "正在验证文件",
        }
    }

    /// 重複マーカー（カード上辺のアイコン）のホバー説明: 移動。
    pub fn dup_marker_moved(self) -> &'static str {
        match self {
            Lang::Japanese => "同じ内容のファイルが、以前の場所からここへ移っています",
            Lang::English  => "A file with the same content has moved here from its previous location",
            Lang::Chinese  => "相同内容的文件已从原位置移到此处",
        }
    }

    /// 重複マーカーのホバー説明: 再取得（同じ内容の別のファイルが既にある）。
    pub fn dup_marker_reacquired(self) -> &'static str {
        match self {
            Lang::Japanese => "同じ内容のファイルが他にもあります。簡易照合で一致していて、評価などは引き継がれています",
            Lang::English  => "Another file with the same content exists. It matched in a quick check, and ratings etc. were carried over",
            Lang::Chinese  => "还有相同内容的文件。快速比对一致，评分等信息已继承",
        }
    }

    /// 重複マーカーのホバー説明: 旧ファイル側（このファイルと同じ内容の、新しいファイルがある）。
    pub fn dup_marker_elsewhere(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルと同じ内容の別のファイルがあります。簡易照合で一致しています",
            Lang::English  => "Another file with the same content as this one exists. It matched in a quick check",
            Lang::Chinese  => "存在与此文件内容相同的其他文件。快速比对一致",
        }
    }

    /// 重複マーカーのホバー説明に添える、クリックでできること（移動以外）。
    pub fn dup_marker_click_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "クリックすると、同じ内容のファイルだけを一覧で見られます",
            Lang::English  => "Click to view only the files with the same content in a list",
            Lang::Chinese  => "点击可在列表中只查看内容相同的文件",
        }
    }

    /// 新しく重複マーカー（移動・再取得）が付いた時のトースト。
    pub fn dup_marker_toast(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("同じ内容のファイルを{n}件検出しました。「重複」列・絞り込みで確認できます"),
            Lang::English  => format!("Detected {n} files with the same content. Check them via the duplicate column or filter"),
            Lang::Chinese  => format!("检测到{n}个内容相同的文件。可通过“重复”列或筛选查看"),
        }
    }

    /// 下段フィルタ行: 重複マーカーを持つファイルだけを出すチェックボックスの名前。
    pub fn dup_filter_label(self) -> &'static str {
        match self {
            Lang::Japanese => "重複",
            Lang::English  => "Duplicates",
            Lang::Chinese  => "重复",
        }
    }

    /// 下段フィルタ行: 「重複」絞り込みの説明。
    pub fn dup_filter_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "移動・再取得のマーカーが付いたファイルだけを表示します（「サムネ類似」も入れると、どちらかが付いたファイルを表示）",
            Lang::English  => "Show only files that carry a moved / re-acquired marker (with \"Thumb similar\" also on, files with either are shown)",
            Lang::Chinese  => "仅显示带有移动/重新获取标记的文件（同时开启“缩略图相似”时，显示带有任一标记的文件）",
        }
    }

    /// 下段フィルタ行: 「正常として消した」マーカーも表示するチェックボックスの名前。
    pub fn dup_show_dismissed_label(self) -> &'static str {
        match self {
            Lang::Japanese => "消去済",
            Lang::English  => "Dismissed",
            Lang::Chinese  => "已清除",
        }
    }

    /// 下段フィルタ行: 「消去済」表示の説明。
    pub fn dup_show_dismissed_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "「正常として消す」を押したマーカーも、グレーのアイコンで表示します",
            Lang::English  => "Also show markers that were dismissed as normal, as grey icons",
            Lang::Chinese  => "同时以灰色图标显示已标记为正常的标记",
        }
    }

    /// 下段フィルタ行: 「？」（似ている画像）が付いたファイルだけを出すチェックボックスの名前。
    pub fn sim_filter_label(self) -> &'static str {
        match self {
            Lang::Japanese => "サムネ類似",
            Lang::English  => "Thumb similar",
            Lang::Chinese  => "缩略图相似",
        }
    }

    /// 下段フィルタ行: 「サムネ類似」絞り込みの説明。
    pub fn sim_filter_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "サムネが似ているファイル（「？」マーカー）だけを表示します（「重複」も入れると、どちらかが付いたファイルを表示）",
            Lang::English  => "Show only files with look-alike thumbnails (\"?\" marker) (with \"Duplicates\" also on, files with either are shown)",
            Lang::Chinese  => "仅显示缩略图相似的文件（“？”标记）（同时开启“重复”时，显示带有任一标记的文件）",
        }
    }

    /// パス行: 似ている画像のしきい値コンボボックスの左に置くラベル。
    pub fn sim_threshold_label(self) -> &'static str {
        match self {
            Lang::Japanese => "サムネ一致閾値",
            Lang::English  => "Thumb match",
            Lang::Chinese  => "缩略图匹配阈值",
        }
    }

    /// パス行: 似ている画像のしきい値(類似度%)コンボボックスの説明。
    pub fn sim_threshold_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "サムネの類似度がこの値以上のファイルに「？」を付けます。高いほど厳密です",
            Lang::English  => "Mark files whose thumbnail similarity is at least this value with \"?\". Higher is stricter",
            Lang::Chinese  => "缩略图相似度不低于此值的文件将标记“？”。越高越严格",
        }
    }

    /// 「？」マーカーのホバー説明。`pct` は最も近い相手との類似度、`count` はしきい値を満たす相手の数。
    pub fn sim_marker_tooltip(self, pct: u8, count: usize) -> String {
        match self {
            Lang::Japanese => format!("サムネが似ているファイルが{count}件あります（最も近いもので類似度 {pct}%）。内容が同じとは限りません"),
            Lang::English  => format!("{count} file(s) with look-alike thumbnails (closest: {pct}% similar). The content may differ"),
            Lang::Chinese  => format!("有{count}个缩略图相似的文件（最接近的相似度 {pct}%）。内容不一定相同"),
        }
    }

    /// 「？」マーカーのホバー説明に添える、クリックでできること。
    pub fn sim_marker_click_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "クリックすると、似ているファイルだけを一覧で見られます",
            Lang::English  => "Click to view only the look-alike files in a list",
            Lang::Chinese  => "点击可在列表中只查看相似的文件",
        }
    }

    /// 灰色の「？」（消した組だけが残っている）のホバー説明。
    pub fn sim_marker_dismissed_tooltip(self, pct: u8, count: usize) -> String {
        match self {
            Lang::Japanese => format!("「正常として消した」似ているファイルが{count}件あります（最も近いもので類似度 {pct}%）"),
            Lang::English  => format!("{count} look-alike file(s) were dismissed as normal (closest: {pct}% similar)"),
            Lang::Chinese  => format!("有{count}个相似文件已被标记为正常（最接近的相似度 {pct}%）"),
        }
    }

    /// 灰色の「？」のホバー説明に添える、クリックでできること。
    pub fn sim_marker_dismissed_click_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "クリックすると、消した組を含めて一覧で見られます。一覧で元に戻せます",
            Lang::English  => "Click to see them in a list, including dismissed ones. You can restore them there",
            Lang::Chinese  => "点击可在列表中查看（含已清除的组），并可在列表中恢复",
        }
    }

    /// 似ている画像ビューの列見出し: 消した組を元に戻すボタンの列。
    pub fn list_col_restore(self) -> &'static str {
        match self {
            Lang::Japanese => "戻す",
            Lang::English  => "Restore",
            Lang::Chinese  => "恢复",
        }
    }

    /// 似ている画像ビューの「元に戻す」ボタンのホバー説明。
    pub fn sim_restore_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "この組の「正常として消す」を取り消します。次の照合から、通常の「？」の相手に戻ります",
            Lang::English  => "Undo \"dismiss as normal\" for this pair. It becomes a normal \"?\" partner again",
            Lang::Chinese  => "撤销此组的“清除为正常”。之后恢复为普通的“？”对象",
        }
    }

    /// 消した組を元に戻した後のトースト。
    pub fn sim_restored_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "消した組を元に戻しました",
            Lang::English  => "Restored the dismissed pair",
            Lang::Chinese  => "已恢复该组",
        }
    }

    /// 似ている画像ビューの「類似度」列で、消した組の行に添える文字。
    pub fn sim_badge_dismissed(self) -> &'static str {
        match self {
            Lang::Japanese => "消去済",
            Lang::English  => "Dismissed",
            Lang::Chinese  => "已清除",
        }
    }

    /// 「消した組」ウィンドウの題名。
    pub fn dismissed_window_title(self) -> &'static str {
        match self {
            Lang::Japanese => "消した組",
            Lang::English  => "Dismissed pairs",
            Lang::Chinese  => "已清除的组",
        }
    }

    /// 「消した組」ウィンドウの説明。
    pub fn dismissed_window_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "「正常として消す」「別物として消す」で消した組の一覧です。行の戻るボタンで取り消します。取り消した組は、次の照合から通常のマーカーに戻ります",
            Lang::English  => "Pairs dismissed as normal / different. Use the restore button on a row to undo. Restored pairs become normal markers again from the next check",
            Lang::Chinese  => "已清除为正常/不同的组。点击行上的恢复按钮即可撤销。撤销后，下次比对时恢复为普通标记",
        }
    }

    /// 「消した組」ウィンドウの節見出し: 重複。
    pub fn dismissed_window_dup_heading(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("重複（正常として消したマーカー）  {n}件"),
            Lang::English  => format!("Duplicates (dismissed as normal)  {n}"),
            Lang::Chinese  => format!("重复（已清除为正常）  {n}个"),
        }
    }

    /// 「消した組」ウィンドウの節見出し: サムネ類似。
    pub fn dismissed_window_sim_heading(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("サムネ類似（別物として消した組）  {n}件"),
            Lang::English  => format!("Thumb similar (dismissed as different)  {n}"),
            Lang::Chinese  => format!("缩略图相似（已清除为不同）  {n}个"),
        }
    }

    /// 「消した組」ウィンドウ: 該当なし。
    pub fn dismissed_window_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "ありません",
            Lang::English  => "None",
            Lang::Chinese  => "无",
        }
    }

    /// 重複先が複数のときの「他N件」。
    pub fn dismissed_window_others(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("他{n}件"),
            Lang::English  => format!("+{n} more"),
            Lang::Chinese  => format!("另有{n}个"),
        }
    }

    /// 重複先のレコードが引けなかったとき。
    pub fn dismissed_window_no_target(self) -> &'static str {
        match self {
            Lang::Japanese => "（重複先の記録なし）",
            Lang::English  => "(no record of the original)",
            Lang::Chinese  => "（无原文件记录）",
        }
    }

    /// ファイルが未確認（実体が見つからなかった）の行に添える文字。
    pub fn dismissed_window_unconfirmed(self) -> &'static str {
        match self {
            Lang::Japanese => "（ファイルが見つかりません）",
            Lang::English  => "(file not found)",
            Lang::Chinese  => "（找不到文件）",
        }
    }

    /// 日時が分からない行。
    pub fn dismissed_window_time_unknown(self) -> &'static str {
        match self {
            Lang::Japanese => "日時不明",
            Lang::English  => "date unknown",
            Lang::Chinese  => "日期未知",
        }
    }

    /// 行ごとの「元に戻す」ボタンのホバー説明。
    pub fn dismissed_window_restore_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "この組の「消す」を取り消して、元に戻します",
            Lang::English  => "Undo the dismissal of this pair",
            Lang::Chinese  => "撤销对此组的清除",
        }
    }

    /// 戻した後のトースト。
    pub fn dismissed_window_restored_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "元に戻しました",
            Lang::English  => "Restored",
            Lang::Chinese  => "已恢复",
        }
    }

    /// 下段フィルタ行の右端の入口のホバー説明。
    pub fn dismissed_window_entry_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "「正常として消した」組の一覧を開きます。行ごとに元に戻せます",
            Lang::English  => "Open the list of dismissed pairs. You can restore each one",
            Lang::Chinese  => "打开已清除组的列表，可逐个恢复",
        }
    }

    /// 似ている画像ビューの告知バー。
    pub fn sim_banner(self) -> &'static str {
        match self {
            Lang::Japanese => "似ている画像ビュー",
            Lang::English  => "Look-alike Images View",
            Lang::Chinese  => "相似图片视图",
        }
    }

    /// 似ている画像ビューの見出し（入口を除いた件数）。
    pub fn sim_view_header(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("サムネが似ているファイル {n}件"),
            Lang::English  => format!("{n} file(s) with look-alike thumbnails"),
            Lang::Chinese  => format!("缩略图相似的文件 {n}个"),
        }
    }

    /// 似ている画像ビューの見出しに添える、消した組の件数。
    pub fn sim_view_dismissed_count(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("（消去済 {n}件）"),
            Lang::English  => format!("({n} dismissed)"),
            Lang::Chinese  => format!("（已清除 {n}个）"),
        }
    }

    /// 似ている画像ビューで、しきい値を満たす相手が無いとき。
    pub fn sim_view_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "似ているファイルはありません（しきい値を下げると増えることがあります）",
            Lang::English  => "No look-alike files (a lower threshold may find more)",
            Lang::Chinese  => "没有相似的文件（降低阈值可能会找到更多）",
        }
    }

    /// 似ている画像ビューの列見出し: 入口との類似度。
    pub fn list_col_similarity(self) -> &'static str {
        match self {
            Lang::Japanese => "類似度",
            Lang::English  => "Similarity",
            Lang::Chinese  => "相似度",
        }
    }

    /// 「この組を正常として消す」を押した後のトースト（別物と判断した組の数）。
    pub fn sim_dismissed_toast(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("{n}組を別物として消しました。しきい値を変えても、この組には「？」を付けません"),
            Lang::English  => format!("Dismissed {n} pair(s) as different. They will not be marked \"?\" again"),
            Lang::Chinese  => format!("已将{n}组标记为不同。之后不再对它们标记“？”"),
        }
    }

    /// 消去済みの再取得マーカーのホバー説明。
    pub fn dup_marker_dismissed(self) -> &'static str {
        match self {
            Lang::Japanese => "正常として消した重複です。簡易照合で一致していました",
            Lang::English  => "A duplicate that was dismissed as normal. It matched in a quick check",
            Lang::Chinese  => "已标记为正常的重复。快速比对一致",
        }
    }

    /// 重複マーカーのポップアップ: 照合の確かさ。
    pub fn dup_popup_quick_match(self) -> &'static str {
        match self {
            Lang::Japanese => "簡易照合で一致しています。中身は全て比べていません",
            Lang::English  => "Matched in a quick check. The whole contents have not been compared",
            Lang::Chinese  => "快速比对一致。尚未比较全部内容",
        }
    }

    /// 類似ファイル一覧: 中央ペイン最上部の告知バーの文言。
    pub fn similar_banner(self) -> &'static str {
        match self {
            Lang::Japanese => "類似ファイルビュー",
            Lang::English  => "Similar Files View",
            Lang::Chinese  => "相似文件视图",
        }
    }

    /// 類似ファイル一覧: 最古のファイルを基準に、全てを完全比較するボタン。
    pub fn similar_compare_all(self) -> &'static str {
        match self {
            Lang::Japanese => "全て完全比較",
            Lang::English  => "Compare all fully",
            Lang::Chinese  => "全部完整比较",
        }
    }

    pub fn similar_compare_cancel_all(self) -> &'static str {
        match self {
            Lang::Japanese => "全て中止",
            Lang::English  => "Cancel all",
            Lang::Chinese  => "全部中止",
        }
    }

    /// 類似ファイル一覧: 完全比較の実行中・順番待ちの組数。
    pub fn similar_compare_running(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("完全比較中 残り{n}組"),
            Lang::English  => format!("Comparing, {n} pairs left"),
            Lang::Chinese  => format!("正在完整比较，剩余{n}组"),
        }
    }

    pub fn similar_compare_done_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "完全比較が終わりました",
            Lang::English  => "Full comparison finished",
            Lang::Chinese  => "完整比较已完成",
        }
    }

    pub fn similar_badge_base(self) -> &'static str {
        match self {
            Lang::Japanese => "基準",
            Lang::English  => "Base",
            Lang::Chinese  => "基准",
        }
    }

    pub fn similar_badge_running(self, pct: u64) -> String {
        match self {
            Lang::Japanese => format!("比較中 {pct}%"),
            Lang::English  => format!("Comparing {pct}%"),
            Lang::Chinese  => format!("比较中 {pct}%"),
        }
    }

    pub fn similar_badge_identical(self) -> &'static str {
        match self {
            Lang::Japanese => "完全一致",
            Lang::English  => "Identical",
            Lang::Chinese  => "完全一致",
        }
    }

    pub fn similar_badge_different(self) -> &'static str {
        match self {
            Lang::Japanese => "内容が異なる",
            Lang::English  => "Different",
            Lang::Chinese  => "内容不同",
        }
    }

    pub fn similar_badge_changed(self) -> &'static str {
        match self {
            Lang::Japanese => "変化で中断",
            Lang::English  => "Changed, stopped",
            Lang::Chinese  => "因变化而中断",
        }
    }

    pub fn similar_badge_failed(self) -> &'static str {
        match self {
            Lang::Japanese => "読み取り不可",
            Lang::English  => "Unreadable",
            Lang::Chinese  => "无法读取",
        }
    }

    /// 類似ファイル一覧の間の「⟳」の説明。
    pub fn similar_reload_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "類似ビューをリロード",
            Lang::English  => "Reload similar view",
            Lang::Chinese  => "重新加载相似视图",
        }
    }

    pub fn similar_dismiss_all(self) -> &'static str {
        match self {
            Lang::Japanese => "この組を正常として消す",
            Lang::English  => "Dismiss this group as normal",
            Lang::Chinese  => "将这组标记为正常并清除",
        }
    }

    /// 「この組を正常として消す」の確認ダイアログ: 表題。
    pub fn similar_dismiss_confirm_title(self) -> &'static str {
        match self {
            Lang::Japanese => "この組を正常として消しますか？",
            Lang::English  => "Dismiss this group as normal?",
            Lang::Chinese  => "要将这组标记为正常并清除吗？",
        }
    }

    pub fn similar_dismiss_confirm_no_delete(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイルは削除されません。消えるのはマーカー（目印）だけです。",
            Lang::English  => "No files are deleted. Only the markers are removed.",
            Lang::Chinese  => "不会删除任何文件。清除的只是标记。",
        }
    }

    /// 類似ファイル一覧（同じ内容）で消すときの説明。
    pub fn similar_dismiss_confirm_same(self) -> &'static str {
        match self {
            Lang::Japanese => "同じ内容のファイルを「分かった上で持っている（問題なし）」として扱い、この組の重複マーカーを表示しないようにします。",
            Lang::English  => "Treats these identical files as kept on purpose (not a problem) and stops showing the duplicate markers for this group.",
            Lang::Chinese  => "将这些内容相同的文件视为有意保留（没有问题），不再显示该组的重复标记。",
        }
    }

    /// 似ている画像ビューで消すときの説明。
    pub fn similar_dismiss_confirm_look_alike(self) -> &'static str {
        match self {
            Lang::Japanese => "基準のファイルと一覧の各ファイルを「似ているが別物」として記録し、この組には「？」マーカーを付けないようにします（しきい値を変えても付きません）。",
            Lang::English  => "Records the base file and each listed file as similar but different, and stops showing the \"?\" marker for these pairs (even if the threshold changes).",
            Lang::Chinese  => "将基准文件与列表中的各文件记录为“相似但不同”，这些组合不再显示“？”标记（更改阈值也不显示）。",
        }
    }

    pub fn similar_dismiss_confirm_undo(self) -> &'static str {
        match self {
            Lang::Japanese => "後から元に戻せます: 下段の「消去済」の右にある ↩ ボタン（消した組の一覧）。確定すると通常の一覧に戻ります。",
            Lang::English  => "You can undo this later with the ↩ button next to \"Dismissed\" in the bottom bar (list of dismissed groups). Confirming returns you to the normal list.",
            Lang::Chinese  => "之后可以撤销：使用底栏“已清除”右侧的 ↩ 按钮（已清除组列表）。确认后返回普通列表。",
        }
    }

    pub fn similar_dismiss_confirm_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "確定",
            Lang::English  => "Confirm",
            Lang::Chinese  => "确定",
        }
    }

    pub fn similar_dismiss_confirm_cancel(self) -> &'static str {
        match self {
            Lang::Japanese => "キャンセル",
            Lang::English  => "Cancel",
            Lang::Chinese  => "取消",
        }
    }

    pub fn similar_dismissed_toast(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("{n}件のマーカーを正常として消しました"),
            Lang::English  => format!("Dismissed {n} markers as normal"),
            Lang::Chinese  => format!("已将{n}个标记清除为正常"),
        }
    }

    pub fn similar_nothing_to_dismiss_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "この組には、消すマーカーがありません",
            Lang::English  => "This group has no markers to dismiss",
            Lang::Chinese  => "这组没有可清除的标记",
        }
    }

    pub fn list_col_base(self) -> &'static str {
        match self {
            Lang::Japanese => "基準",
            Lang::English  => "Base",
            Lang::Chinese  => "基准",
        }
    }

    pub fn similar_base_tip_set(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルを完全比較の基準にする",
            Lang::English  => "Use this file as the base for full comparison",
            Lang::Chinese  => "将此文件作为完整比较的基准",
        }
    }

    pub fn similar_base_tip_current(self) -> &'static str {
        match self {
            Lang::Japanese => "完全比較の基準",
            Lang::English  => "Base for full comparison",
            Lang::Chinese  => "完整比较的基准",
        }
    }

    pub fn list_col_compare(self) -> &'static str {
        match self {
            Lang::Japanese => "完全比較",
            Lang::English  => "Full compare",
            Lang::Chinese  => "完整比较",
        }
    }

    /// 類似ファイル一覧: 元のフォルダ表示へ戻るボタン。
    pub fn similar_back(self) -> &'static str {
        match self {
            Lang::Japanese => "通常の一覧に戻る",
            Lang::English  => "Back to normal list",
            Lang::Chinese  => "返回普通列表",
        }
    }

    /// 類似ファイル一覧: 収集中の表示。
    pub fn similar_loading(self) -> &'static str {
        match self {
            Lang::Japanese => "同じ内容のファイルを集めています",
            Lang::English  => "Collecting files with the same content",
            Lang::Chinese  => "正在收集内容相同的文件",
        }
    }

    /// 類似ファイル一覧: 見出し（並べた件数）。
    pub fn similar_header(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("同じ内容のファイル {n}件"),
            Lang::English  => format!("{n} files with the same content"),
            Lang::Chinese  => format!("内容相同的文件 {n}个"),
        }
    }

    /// 類似ファイル一覧: 消失・オフラインで並べられなかったファイルがある旨の1行。
    pub fn similar_unlisted(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("確認できないファイルが別に{n}件あります"),
            Lang::English  => format!("{n} more files cannot be checked"),
            Lang::Chinese  => format!("另有{n}个文件无法确认"),
        }
    }

    /// 類似ファイル一覧: 並べられないファイルの状態（ホバーの一覧に添える）。
    pub fn similar_unlisted_offline(self) -> &'static str {
        match self {
            Lang::Japanese => "オフライン",
            Lang::English  => "Offline",
            Lang::Chinese  => "离线",
        }
    }

    pub fn similar_unlisted_missing(self) -> &'static str {
        match self {
            Lang::Japanese => "見つからない",
            Lang::English  => "Not found",
            Lang::Chinese  => "找不到",
        }
    }

    /// 類似ファイル一覧: 並べられるファイルが無いときの案内。
    pub fn similar_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "比較できる類似ファイルがありません",
            Lang::English  => "No similar files to compare",
            Lang::Chinese  => "没有可比较的相似文件",
        }
    }

    /// 管理データ内の重複・曖昧で、引き継ぎ元を自動では決められなかった時の通知（件数は新しく増えた分）。
    pub fn identity_pending_toast(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("管理データ内に同じ内容のファイルが複数あり、引き継ぎ元を決められませんでした（{n}件）"),
            Lang::English  => format!("Several files with the same content exist in the managed data, so the source to inherit from could not be decided ({n})"),
            Lang::Chinese  => format!("管理数据中存在多个内容相同的文件，无法确定继承来源（{n}件）"),
        }
    }

    // ---- 起動時の自動バックアップ失敗の確認 ----

    pub fn bkfail_title(self) -> &'static str {
        self.idres_pick(
            "データベースのバックアップに失敗しました",
            "Failed to back up the database",
            "数据库备份失败",
        )
    }

    /// FP仕様のDBでは、既に新方式で動いている旨に差し替える。
    pub fn bkfail_body(self, identity_spec: bool) -> &'static str {
        if identity_spec {
            self.idres_pick(
                "データベースの自動バックアップを作れませんでした。このデータベースは、すでにファイルの内容で管理する新方式で動いています。続行しても、データはそのまま使えます。",
                "The automatic backup of the database could not be created. This database is already managed by file content (the new method). You can continue and keep using your data as is.",
                "无法创建数据库的自动备份。此数据库已按文件内容管理（新方式）。继续使用不会影响现有数据。",
            )
        } else {
            self.idres_pick(
                "ファイルを内容で管理する新方式へ移行する前の、データベースのバックアップを作れませんでした。バックアップ無しで移行すると、旧バージョンへ戻したときに元の状態へ戻せなくなる可能性があります。「新方式を使わずに続行」を選ぶと、今回の起動だけ従来の方式で動かし、次回の起動でバックアップを再試行します。",
                "A backup of the database could not be created before moving to the new method that manages files by content. Without a backup, you may not be able to restore the original state if you go back to an older version. \"Continue without the new method\" runs this session with the previous method only, and retries the backup on the next launch.",
                "在迁移到按文件内容管理的新方式之前，无法创建数据库备份。没有备份时，回到旧版本后可能无法恢复原来的状态。选择“不使用新方式继续”将仅在本次启动使用原有方式，并在下次启动时重试备份。",
            )
        }
    }

    pub fn bkfail_reason_label(self) -> &'static str {
        self.idres_pick("理由: ", "Reason: ", "原因：")
    }

    pub fn bkfail_continue(self, identity_spec: bool) -> &'static str {
        if identity_spec {
            self.idres_pick("続行", "Continue", "继续")
        } else {
            self.idres_pick(
                "バックアップ無しで移行して続行",
                "Migrate without a backup and continue",
                "不备份直接迁移并继续",
            )
        }
    }

    pub fn bkfail_continue_without_identity(self) -> &'static str {
        self.idres_pick(
            "新方式を使わずに続行（今回の起動のみ）",
            "Continue without the new method (this session only)",
            "不使用新方式继续（仅本次启动）",
        )
    }

    pub fn bkfail_quit(self) -> &'static str {
        self.idres_pick("終了", "Quit", "退出")
    }

    // ---- 1.11の起動時の注意ダイアログ ----

    pub fn relnotice_title(self) -> &'static str {
        self.idres_pick(
            "1.11 へようこそ：記録の管理方式が変わりました",
            "Welcome to 1.11: how your records are managed has changed",
            "欢迎使用 1.11：记录的管理方式已改变",
        )
    }

    /// 段落は空行（\n\n）で区切る。
    pub fn relnotice_body(self) -> &'static str {
        self.idres_pick(
            "ファイルを「パス」ではなく「内容」で見分ける方式に移行しました。この移行は元に戻せません。旧バージョンに戻す場合は、自動で取ったバックアップを手動で復元してください。\n\n\
             移行は、フォルダを開いたときに順次行われます（起動の数秒後から、裏でも少しずつ進みます）。次の機能は、移行が済んだ範囲でしか正しく働きません。\n\
             ・タグ検索：移行済みのファイルだけが対象です\n\
             ・重複マーカー／類似画像マーカー（？）：開いたことのあるフォルダの間でだけ検出されます\n\n\
             普段使うフォルダを一度ずつ開いてください。初回は「ファイル検証中」やサムネの計算で、いつもより時間がかかります。",
            "Files are now recognized by their content instead of their path. This migration cannot be undone. To go back to an older version, restore the automatic backup by hand.\n\n\
             The migration happens as you open folders (a little more runs in the background a few seconds after launch). The following features only work correctly for what has already been migrated:\n\
             - Tag search: only migrated files are searched\n\
             - Duplicate / similar image markers (?): detected only among folders you have opened before\n\n\
             Please open each of your usual folders once. The first time takes longer than usual because of \"Verifying files\" and thumbnail calculations.",
            "现在按“内容”而不是“路径”来识别文件。此迁移无法撤销。若要退回旧版本，请手动恢复自动备份。\n\n\
             迁移会在您打开文件夹时依次进行（启动数秒后也会在后台少量进行）。以下功能只对已迁移的范围正常工作：\n\
             ・标签搜索：仅限已迁移的文件\n\
             ・重复标记／相似图片标记（？）：仅在您打开过的文件夹之间检测\n\n\
             请把常用的文件夹各打开一次。首次打开会因“正在验证文件”和缩略图计算而比平时慢。",
        )
    }

    /// バックアップの場所の案内（設定画面の「エクスプローラー」タブ内）。
    pub fn relnotice_backup_hint(self) -> &'static str {
        self.idres_pick(
            "バックアップの場所：設定 → エクスプローラー → データベース管理 → バックアップフォルダを開く",
            "Where the backup is: Settings → Explorer → Database management → Open backup folder",
            "备份位置：设置 → 资源管理器 → 数据库管理 → 打开备份文件夹",
        )
    }

    pub fn relnotice_ok(self) -> &'static str {
        self.idres_pick("OK", "OK", "确定")
    }

    // ---- DB内の重複の解決（解決UI）----

    fn idres_pick(self, ja: &'static str, en: &'static str, zh: &'static str) -> &'static str {
        match self {
            Lang::Japanese => ja,
            Lang::English => en,
            Lang::Chinese => zh,
        }
    }

    pub fn idres_button(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("DB内の重複の解決（{n}）"),
            Lang::English => format!("Resolve duplicates in DB ({n})"),
            Lang::Chinese => format!("解决数据库内的重复（{n}）"),
        }
    }

    pub fn idres_list_title(self) -> &'static str {
        self.idres_pick("未解決の項目", "Unresolved items", "未解决的项目")
    }

    pub fn idres_list_intro1(self) -> &'static str {
        self.idres_pick(
            "このアプリは、ファイルの内容で「同じファイル」かを見分け、移動や名前の変更のあとも評価・タグ・お気に入りなどを引き継いでいます。",
            "This app recognizes the same file by its content, and carries ratings, tags, favorites, etc. over after a move or rename.",
            "本应用通过文件内容识别“同一文件”，在移动或重命名后仍会保留评分、标签、收藏等。",
        )
    }

    pub fn idres_list_intro2(self) -> &'static str {
        self.idres_pick(
            "ただし、管理データ（DB）に同じ内容のファイルが複数あると、どれがどれの続きなのかを自動では決められないことがあります。ここで、その判断をしてください。",
            "However, when the managed data (DB) contains several files with the same content, the app sometimes cannot decide automatically which one continues which. Please decide here.",
            "但是，当管理数据（DB）中有多个内容相同的文件时，应用有时无法自动判断哪个是哪个的延续。请在此处决定。",
        )
    }

    pub fn idres_list_note(self) -> &'static str {
        self.idres_pick(
            "ストレージ全体の重複検索ではありません（管理データに記録のないファイルは対象外）。解決しなくてもアプリは使えますが、解決するまで該当ファイルは記録なしで表示されます。",
            "This is not a duplicate search of your whole storage (files not recorded in the managed data are not covered). You can keep using the app without resolving, but the files concerned are shown without records until resolved.",
            "这不是对整个存储的重复搜索（管理数据中没有记录的文件不在范围内）。不解决也可以继续使用，但在解决之前相关文件将显示为没有记录。",
        )
    }

    pub fn idres_filter_label(self) -> &'static str {
        self.idres_pick("絞り込み:", "Filter:", "筛选：")
    }

    pub fn idres_shown(self, shown: usize, total: usize) -> String {
        match self {
            Lang::Japanese => format!("表示 {shown} / {total} 件"),
            Lang::English => format!("Showing {shown} / {total}"),
            Lang::Chinese => format!("显示 {shown} / {total} 项"),
        }
    }

    pub fn idres_col_kind(self) -> &'static str {
        self.idres_pick("種別", "Type", "类型")
    }
    pub fn idres_col_target(self) -> &'static str {
        self.idres_pick("対象ファイル", "File", "目标文件")
    }
    pub fn idres_col_candidates(self) -> &'static str {
        self.idres_pick("候補", "Candidates", "候选")
    }
    pub fn idres_col_detected(self) -> &'static str {
        self.idres_pick("検出日", "Detected", "检测日")
    }
    pub fn idres_col_until(self) -> &'static str {
        self.idres_pick("削除まで", "Until removal", "距离删除")
    }
    pub fn idres_col_select(self) -> &'static str {
        self.idres_pick("選択", "Select", "选择")
    }
    pub fn idres_col_path(self) -> &'static str {
        self.idres_pick("パス", "Path", "路径")
    }
    pub fn idres_col_state(self) -> &'static str {
        self.idres_pick("状態", "State", "状态")
    }
    pub fn idres_col_size(self) -> &'static str {
        self.idres_pick("サイズ", "Size", "大小")
    }
    pub fn idres_col_mtime(self) -> &'static str {
        self.idres_pick("更新日時", "Modified", "修改时间")
    }
    pub fn idres_col_rating(self) -> &'static str {
        "★"
    }
    pub fn idres_col_tags(self) -> &'static str {
        self.idres_pick("タグ", "Tags", "标签")
    }
    pub fn idres_col_favorite(self) -> &'static str {
        self.idres_pick("お気に入り", "Favorite", "收藏")
    }

    pub fn idres_empty(self) -> &'static str {
        self.idres_pick("未解決の項目はありません", "No unresolved items", "没有未解决的项目")
    }

    pub fn idres_until_note(self) -> &'static str {
        self.idres_pick(
            "「削除まで」: 見つからないファイルの記録が自動で削除されるまでの日数です（設定→その他で変更）。削除されると、その候補は選べなくなります。",
            "\"Until removal\": days until the record of a missing file is deleted automatically (change in Settings > Other). Once deleted, that candidate can no longer be chosen.",
            "“距离删除”：找不到的文件的记录被自动删除前的天数（可在 设置→其他 中更改）。删除后，该候选将无法再选择。",
        )
    }

    pub fn idres_btn_proceed(self) -> &'static str {
        self.idres_pick("解決へ進む", "Resolve", "前往解决")
    }
    pub fn idres_btn_close(self) -> &'static str {
        self.idres_pick("閉じる", "Close", "关闭")
    }
    pub fn idres_btn_confirm(self) -> &'static str {
        self.idres_pick(
            "選択した項目を参照元として確定する",
            "Confirm the selected item as the source",
            "将所选项确定为参照来源",
        )
    }
    pub fn idres_btn_skip(self) -> &'static str {
        self.idres_pick("引き継がない（空のまま）", "Do not inherit (leave empty)", "不继承（保持为空）")
    }
    pub fn idres_btn_back(self) -> &'static str {
        self.idres_pick("戻る", "Back", "返回")
    }

    pub fn idres_kind(self, kind: crate::identity_pending::PendingKind) -> &'static str {
        use crate::identity_pending::PendingKind::*;
        match kind {
            CopySource => self.idres_pick("引き継ぎ元の選択", "Choose source to inherit from", "选择继承来源"),
            MoveTarget => self.idres_pick("移動元の選択", "Choose origin of the move", "选择移动来源"),
            FavoriteHandover => self.idres_pick("お気に入りの引き継ぎ", "Hand over favorite", "转移收藏"),
        }
    }

    pub fn idres_until_none(self) -> &'static str {
        self.idres_pick("期限なし", "No limit", "无期限")
    }
    pub fn idres_until_due(self) -> &'static str {
        self.idres_pick("次回整理で削除", "Removed at next cleanup", "下次清理时删除")
    }
    pub fn idres_until_days(self, days: i64) -> String {
        match self {
            Lang::Japanese => format!("残り {days} 日"),
            Lang::English => format!("{days} days left"),
            Lang::Chinese => format!("剩余 {days} 天"),
        }
    }

    pub fn idres_detail_title(self, kind: &str) -> String {
        match self {
            Lang::Japanese => format!("参照元の選択 ─ {kind}"),
            Lang::English => format!("Choose source - {kind}"),
            Lang::Chinese => format!("选择参照来源 - {kind}"),
        }
    }
    pub fn idres_target_label(self) -> &'static str {
        self.idres_pick("対象ファイル", "Target file", "目标文件")
    }
    pub fn idres_what_happened(self) -> &'static str {
        self.idres_pick("何が起きたか", "What happened", "发生了什么")
    }
    pub fn idres_why_manual(self) -> &'static str {
        self.idres_pick(
            "なぜ自動では決められないか",
            "Why it cannot be decided automatically",
            "为何无法自动决定",
        )
    }
    pub fn idres_what_to_do(self) -> &'static str {
        self.idres_pick("していただくこと", "What you need to do", "需要您做的")
    }
    pub fn idres_will_confirm(self) -> &'static str {
        self.idres_pick("確定すると", "If you confirm", "确定后")
    }
    pub fn idres_will_skip(self) -> &'static str {
        self.idres_pick(
            "「引き継がない（空のまま）」にすると",
            "If you choose \"Do not inherit (leave empty)\"",
            "选择“不继承（保持为空）”后",
        )
    }
    pub fn idres_will_back(self) -> &'static str {
        self.idres_pick("「戻る」と", "If you choose \"Back\"", "选择“返回”后")
    }
    pub fn idres_back_text(self) -> &'static str {
        self.idres_pick(
            "何も変えず一覧へ戻ります。保留の間、対象は記録のないまま表示されます（評価などを付ければ、そのファイルの記録になります）。",
            "Nothing is changed and you return to the list. While on hold, the target is shown without records (if you add a rating etc., that becomes the file's own record).",
            "不做任何更改并返回列表。保留期间，目标将显示为没有记录（若添加评分等，则成为该文件自己的记录）。",
        )
    }

    pub fn idres_candidates_heading(self, kind: crate::identity_pending::PendingKind) -> &'static str {
        use crate::identity_pending::PendingKind::*;
        match kind {
            CopySource => self.idres_pick(
                "管理データ内の、同じ内容のファイル（参照元の候補）",
                "Files with the same content in the managed data (candidates for the source)",
                "管理数据内内容相同的文件（参照来源候选）",
            ),
            MoveTarget => self.idres_pick(
                "管理データ内の、同じ内容の消えているファイル（移動元の候補）",
                "Missing files with the same content in the managed data (candidates for the origin)",
                "管理数据内内容相同且已丢失的文件（移动来源候选）",
            ),
            FavoriteHandover => self.idres_pick(
                "管理データ内の、同じ内容のファイル（お気に入りの移し先の候補）",
                "Files with the same content in the managed data (candidates to receive the favorite)",
                "管理数据内内容相同的文件（收藏转移目标候选）",
            ),
        }
    }

    pub fn idres_state_present(self) -> &'static str {
        self.idres_pick("現存", "Exists", "存在")
    }
    pub fn idres_state_missing(self) -> &'static str {
        self.idres_pick("消えている", "Missing", "已丢失")
    }
    pub fn idres_state_offline(self) -> &'static str {
        self.idres_pick("確認できない", "Unavailable", "无法确认")
    }
    pub fn idres_yes(self) -> &'static str {
        self.idres_pick("あり", "Yes", "有")
    }
    pub fn idres_no(self) -> &'static str {
        self.idres_pick("なし", "No", "无")
    }

    pub fn idres_situation(self, kind: crate::identity_pending::PendingKind, target: &str, n: usize) -> String {
        use crate::identity_pending::PendingKind::*;
        match (kind, self) {
            (CopySource, Lang::Japanese) => format!("「{target}」は、管理データにすでにある {n} 個のファイルと同じ内容です。コピーされたファイルかもしれません。"),
            (CopySource, Lang::English) => format!("\"{target}\" has the same content as {n} files already in the managed data. It may be a copy."),
            (CopySource, Lang::Chinese) => format!("“{target}”与管理数据中已有的 {n} 个文件内容相同。它可能是复制出来的文件。"),
            (MoveTarget, Lang::Japanese) => format!("新しく見つかった「{target}」は、管理データにある「見つからなくなった」{n} 個のファイルと同じ内容です。移動または名前の変更で現れたのかもしれません。"),
            (MoveTarget, Lang::English) => format!("The newly found \"{target}\" has the same content as {n} files in the managed data that can no longer be found. It may have appeared through a move or rename."),
            (MoveTarget, Lang::Chinese) => format!("新发现的“{target}”与管理数据中 {n} 个“已找不到”的文件内容相同。它可能是因移动或重命名而出现的。"),
            (FavoriteHandover, Lang::Japanese) => format!("お気に入りに登録されていた「{target}」が見つからなくなりました。管理データには、同じ内容のファイルが別の場所に {n} 個あります。"),
            (FavoriteHandover, Lang::English) => format!("\"{target}\", which was registered as a favorite, can no longer be found. The managed data has {n} files with the same content in other places."),
            (FavoriteHandover, Lang::Chinese) => format!("已收藏的“{target}”找不到了。管理数据中在其他位置有 {n} 个内容相同的文件。"),
        }
    }

    pub fn idres_reason(self, kind: crate::identity_pending::PendingKind) -> &'static str {
        use crate::identity_pending::PendingKind::*;
        match kind {
            CopySource => self.idres_pick(
                "コピー元の候補が複数あり、評価やタグなどの記録がそれぞれ違うため、どの記録を引き継ぐべきかをアプリは判断できません。誤って引き継ぐと、別のファイルの評価やタグが付いてしまいます。",
                "There are several candidates for the copy source and their records (ratings, tags, etc.) differ, so the app cannot judge which record to inherit. Inheriting the wrong one would attach another file's rating or tags.",
                "复制来源有多个候选，且各自的评分、标签等记录不同，应用无法判断应继承哪一个。若继承错误，会附上其他文件的评分或标签。",
            ),
            MoveTarget => self.idres_pick(
                "移動元の候補が複数あり、どのファイルが移動してきたのかをアプリは判断できません。誤って選ぶと、別のファイルの記録（評価・タグ・お気に入りなど）を取り違えてしまいます。",
                "There are several candidates for the origin, so the app cannot judge which file was moved here. Choosing wrongly would mix up another file's records (ratings, tags, favorites, etc.).",
                "移动来源有多个候选，应用无法判断是哪个文件被移动过来。若选错，会弄混其他文件的记录（评分、标签、收藏等）。",
            ),
            FavoriteHandover => self.idres_pick(
                "別の場所へ移動しただけなのか、コピーしてから元を消したのかを、アプリは区別できません。移動しただけなら、そのファイルを開いた時に記録は自動で追従します。勝手にお気に入りを移すと、別のファイルに付けてしまうおそれがあります。",
                "The app cannot tell whether the file was simply moved elsewhere or copied and then deleted. If it was only moved, its records follow automatically when that file is opened. Moving the favorite on its own risks attaching it to a different file.",
                "应用无法区分是仅移动到了别处，还是复制后删除了原文件。若只是移动，打开该文件时记录会自动跟随。擅自转移收藏可能会附到其他文件上。",
            ),
        }
    }

    pub fn idres_ask(self, kind: crate::identity_pending::PendingKind) -> &'static str {
        use crate::identity_pending::PendingKind::*;
        match kind {
            CopySource => self.idres_pick(
                "記録を引き継ぎたいファイルを、下の一覧から 1 つ選んでください。",
                "Choose one file from the list below to inherit the records from.",
                "请从下方列表中选择一个要继承其记录的文件。",
            ),
            MoveTarget => self.idres_pick(
                "移動元だったと思うファイルを、下の一覧から 1 つ選んでください。",
                "Choose one file from the list below that you think was the origin.",
                "请从下方列表中选择一个您认为是移动来源的文件。",
            ),
            FavoriteHandover => self.idres_pick(
                "お気に入りを移したいファイルを、下の一覧から 1 つ選んでください。",
                "Choose one file from the list below to hand the favorite over to.",
                "请从下方列表中选择一个要转移收藏的文件。",
            ),
        }
    }

    pub fn idres_on_confirm(self, kind: crate::identity_pending::PendingKind, target: &str) -> String {
        use crate::identity_pending::PendingKind::*;
        match (kind, self) {
            (CopySource, Lang::Japanese) => format!("確定すると、選んだファイルの★・タグ・しおり・見開き・ソート・登録サムネが「{target}」に複製されます。以後は別々に管理され、お気に入りは複製されません。"),
            (CopySource, Lang::English) => format!("If you confirm, the selected file's rating, tags, bookmark, spread, sort and registered thumbnail are copied to \"{target}\". From then on they are managed separately, and the favorite is not copied."),
            (CopySource, Lang::Chinese) => format!("确定后，所选文件的评分、标签、书签、跨页、排序和已登记缩略图将复制到“{target}”。此后二者各自独立管理，收藏不会被复制。"),
            (MoveTarget, Lang::Japanese) => format!("確定すると、選んだファイルの記録（お気に入りを含む）が「{target}」に移り、その分の「見つからないファイル」の記録が整理されます。選ばなかった候補は、保持日数が過ぎると自動で削除されます。"),
            (MoveTarget, Lang::English) => format!("If you confirm, the selected file's records (including the favorite) move to \"{target}\" and the corresponding missing-file record is tidied up. Candidates you did not choose are deleted automatically after the retention period."),
            (MoveTarget, Lang::Chinese) => format!("确定后，所选文件的记录（包括收藏）将转移到“{target}”，相应的“找不到的文件”记录会被整理。未选的候选将在保留期过后自动删除。"),
            (FavoriteHandover, Lang::Japanese) => format!("確定すると、「{target}」のお気に入りが選んだファイルに移り、お気に入り一覧で実在するファイルとして表示されます。"),
            (FavoriteHandover, Lang::English) => format!("If you confirm, the favorite of \"{target}\" moves to the selected file and shows up in the favorites list as an existing file."),
            (FavoriteHandover, Lang::Chinese) => format!("确定后，“{target}”的收藏将转移到所选文件，并在收藏列表中作为实际存在的文件显示。"),
        }
    }

    pub fn idres_on_skip(self, kind: crate::identity_pending::PendingKind, target: &str) -> String {
        use crate::identity_pending::PendingKind::*;
        match (kind, self) {
            (CopySource, Lang::Japanese) => format!("「{target}」は、記録のない新しいファイルとして扱います。"),
            (CopySource, Lang::English) => format!("\"{target}\" is treated as a new file without records."),
            (CopySource, Lang::Chinese) => format!("“{target}”将作为没有记录的新文件处理。"),
            (MoveTarget, Lang::Japanese) => format!("「{target}」は記録のない新しいファイルとして扱い、候補の記録は「見つからないファイル」のまま残ります。"),
            (MoveTarget, Lang::English) => format!("\"{target}\" is treated as a new file without records, and the candidates' records remain as missing files."),
            (MoveTarget, Lang::Chinese) => format!("“{target}”将作为没有记录的新文件处理，候选的记录仍保留为“找不到的文件”。"),
            (FavoriteHandover, Lang::Japanese) => format!("お気に入りは「{target}」のまま残り（実体なしで表示）、保持日数が過ぎると自動で削除されます。"),
            (FavoriteHandover, Lang::English) => format!("The favorite stays with \"{target}\" (shown without an actual file) and is deleted automatically after the retention period."),
            (FavoriteHandover, Lang::Chinese) => format!("收藏仍保留在“{target}”上（显示为无实际文件），保留期过后自动删除。"),
        }
    }

    pub fn idres_done(self, target: &str) -> String {
        match self {
            Lang::Japanese => format!("「{target}」の参照元を確定しました"),
            Lang::English => format!("Confirmed the source for \"{target}\""),
            Lang::Chinese => format!("已确定“{target}”的参照来源"),
        }
    }

    pub fn idres_skipped(self, target: &str) -> String {
        match self {
            Lang::Japanese => format!("「{target}」は引き継がずに確定しました"),
            Lang::English => format!("\"{target}\" was confirmed without inheriting"),
            Lang::Chinese => format!("“{target}”已确定为不继承"),
        }
    }

    /// 解決に失敗した理由。`code` は解決UI側が `ResolveError` から決める固定の識別子。
    pub fn idres_error(self, code: &str) -> &'static str {
        match code {
            "not_found" => self.idres_pick("この項目は既に解決されています（一覧を更新しました）", "This item has already been resolved (the list was refreshed)", "该项目已解决（列表已刷新）"),
            "not_candidate" => self.idres_pick("選んだ項目は候補にありません", "The selected item is not a candidate", "所选项不在候选中"),
            "subject_gone" => self.idres_pick("対象のファイルの記録が見つかりません", "The record of the target file was not found", "找不到目标文件的记录"),
            "source_gone" => self.idres_pick("参照元の記録が見つかりません（保持期間を過ぎて削除された可能性があります）", "The record of the source was not found (it may have been deleted after the retention period)", "找不到参照来源的记录（可能已在保留期过后被删除）"),
            "subject_has_data" => self.idres_pick("対象に既に記録が付いているため、適用しませんでした（記録を潰さないため）", "Not applied because the target already has records (to avoid overwriting them)", "目标已有记录，因此未应用（避免覆盖记录）"),
            "no_favorite" => self.idres_pick("移すお気に入りがありません", "There is no favorite to hand over", "没有可转移的收藏"),
            _ => self.idres_pick("保存に失敗しました", "Failed to save", "保存失败"),
        }
    }

    pub fn card_info_name(self) -> &'static str {
        match self {
            Lang::Japanese => "情報:名前",
            Lang::English  => "Info: Name",
            Lang::Chinese  => "信息:名称",
        }
    }

    pub fn card_info_name_date(self) -> &'static str {
        match self {
            Lang::Japanese => "情報:名前+日付",
            Lang::English  => "Info: Name+Date",
            Lang::Chinese  => "信息:名称+日期",
        }
    }

    pub fn card_info_name_date_size(self) -> &'static str {
        match self {
            Lang::Japanese => "情報:名前+日付+容量",
            Lang::English  => "Info: Name+Date+Size",
            Lang::Chinese  => "信息:名称+日期+大小",
        }
    }

    /// 評価帯の星の行: 未評価のとき星の代わりに出す文字
    pub fn rating_unrated(self) -> &'static str {
        match self {
            Lang::Japanese => "未評価",
            Lang::English  => "Unrated",
            Lang::Chinese  => "未评价",
        }
    }

    /// 訪問回数が0（一度も開いていない、または手動で0に戻した）ときの表示。リストとカードで共通。
    pub fn visit_unvisited(self) -> &'static str {
        match self {
            Lang::Japanese => "未訪問",
            Lang::English  => "Unvisited",
            Lang::Chinese  => "未访问",
        }
    }

    /// カードの訪問回数の行。0回は「未訪問」だけに置き換える（評価行の「未評価」と対になる）。
    pub fn visit_count_line(self, n: u32) -> String {
        if n == 0 {
            return self.visit_unvisited().to_string();
        }
        match self {
            Lang::Japanese => format!("訪問回数：{n}回"),
            Lang::English  => format!("Visits: {n}"),
            Lang::Chinese  => format!("访问次数：{n}次"),
        }
    }

    pub fn card_rating_off(self) -> &'static str {
        match self {
            Lang::Japanese => "情報2:OFF",
            Lang::English  => "Info2: Off",
            Lang::Chinese  => "信息2:关",
        }
    }

    pub fn card_rating_stars(self) -> &'static str {
        match self {
            Lang::Japanese => "情報2:★",
            Lang::English  => "Info2: ★",
            Lang::Chinese  => "信息2:★",
        }
    }

    pub fn card_rating_visits(self) -> &'static str {
        match self {
            Lang::Japanese => "情報2:回数",
            Lang::English  => "Info2: Visits",
            Lang::Chinese  => "信息2:次数",
        }
    }

    pub fn card_rating_stars_visits(self) -> &'static str {
        match self {
            Lang::Japanese => "情報2:★+回数",
            Lang::English  => "Info2: ★+Visits",
            Lang::Chinese  => "信息2:★+次数",
        }
    }

    pub fn rotate_ccw(self) -> &'static str {
        match self {
            Lang::Japanese => "反時計回りに回転",
            Lang::English  => "Rotate counter-clockwise",
            Lang::Chinese  => "逆时针旋转",
        }
    }

    pub fn rotate_cw(self) -> &'static str {
        match self {
            Lang::Japanese => "時計回りに回転",
            Lang::English  => "Rotate clockwise",
            Lang::Chinese  => "顺时针旋转",
        }
    }

    pub fn rotation_carry_over_label(self) -> &'static str {
        match self {
            Lang::Japanese => "回転を引き継ぐ",
            Lang::English  => "Carry over rotation",
            Lang::Chinese  => "旋转跨页保留",
        }
    }

    pub fn exif_orientation_toolbar_label(self) -> &'static str {
        match self {
            Lang::Japanese => "EXIF回転",
            Lang::English  => "Exif rotation",
            Lang::Chinese  => "Exif旋转",
        }
    }

    /// ツールバーの[翻訳]ボタン(OCR/翻訳子ウィンドウの開閉トグル)。英語のみ幅を抑えて[Tr.]。
    pub fn toolbar_translate_toggle_label(self) -> &'static str {
        match self {
            Lang::Japanese => "翻訳",
            Lang::English  => "[Tr.]",
            Lang::Chinese  => "翻译",
        }
    }

    /// 上記ボタンのホバーツールチップ。押せない場合は理由を説明する。
    pub fn toolbar_translate_toggle_tip(self, enabled: bool) -> &'static str {
        match (self, enabled) {
            (Lang::Japanese, true)  => "OCR/翻訳ウィンドウの表示切替",
            (Lang::Japanese, false) => "設定タブで疎通確認と翻訳モデルの選択が必要です",
            (Lang::English, true)   => "Toggle the OCR/translation window",
            (Lang::English, false)  => "Test the connection and select a translation model in Settings first",
            (Lang::Chinese, true)   => "切换OCR/翻译窗口显示",
            (Lang::Chinese, false)  => "请先在设置中测试连接并选择翻译模型",
        }
    }

    pub fn page_single(self) -> &'static str {
        match self {
            Lang::Japanese => "[単ページ]",
            Lang::English  => "[Single]",
            Lang::Chinese  => "[单页]",
        }
    }

    pub fn page_spread_left(self) -> &'static str {
        match self {
            Lang::Japanese => "[見開き左]",
            Lang::English  => "[Spread L]",
            Lang::Chinese  => "[双页左]",
        }
    }

    pub fn page_spread_right(self) -> &'static str {
        match self {
            Lang::Japanese => "[見開き右]",
            Lang::English  => "[Spread R]",
            Lang::Chinese  => "[双页右]",
        }
    }

    /// ページモード切替トースト用文言（角括弧なし）。
    pub fn toast_page_mode_single(self) -> &'static str {
        match self {
            Lang::Japanese => "単ページ",
            Lang::English  => "Single Page",
            Lang::Chinese  => "单页",
        }
    }

    pub fn toast_page_mode_spread_left(self) -> &'static str {
        match self {
            Lang::Japanese => "見開き 左綴じ",
            Lang::English  => "Spread (Left-bound)",
            Lang::Chinese  => "跨页（左翻）",
        }
    }

    pub fn toast_page_mode_spread_right(self) -> &'static str {
        match self {
            Lang::Japanese => "見開き 右綴じ",
            Lang::English  => "Spread (Right-bound)",
            Lang::Chinese  => "跨页（右翻）",
        }
    }

    /// 見開きオフセット変更トースト用文言（前後ボタン・キーボード・循環ボタン共通）。
    pub fn toast_spread_offset_minus_one(self) -> &'static str {
        match self {
            Lang::Japanese => "見開きのオフセットを-1で設定しました",
            Lang::English  => "Spread offset set to -1",
            Lang::Chinese  => "跨页偏移已设为 -1",
        }
    }

    pub fn toast_spread_offset_zero(self) -> &'static str {
        match self {
            Lang::Japanese => "見開きのオフセットなしに設定しました",
            Lang::English  => "Spread offset cleared",
            Lang::Chinese  => "已清除跨页偏移",
        }
    }

    pub fn toast_spread_offset_plus_one(self) -> &'static str {
        match self {
            Lang::Japanese => "見開きのオフセットを+1で設定しました",
            Lang::English  => "Spread offset set to +1",
            Lang::Chinese  => "跨页偏移已设为 +1",
        }
    }

    /// ウィンドウスロット適用トースト用文言（F5〜F8・パレット個別ボタン・循環ボタン共通）。
    pub fn toast_slot_applied(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("スロット{n}のウィンドウ位置とサイズを復元しました"),
            Lang::English  => format!("Restored window position and size from slot {n}"),
            Lang::Chinese  => format!("已从插槽{n}恢复窗口位置和大小"),
        }
    }

    pub fn spread_back(self) -> &'static str {
        match self {
            Lang::Japanese => "[1P戻す]",
            Lang::English  => "[←1P]",
            Lang::Chinese  => "[←1页]",
        }
    }

    pub fn spread_fwd(self) -> &'static str {
        match self {
            Lang::Japanese => "[1P進む]",
            Lang::English  => "[1P→]",
            Lang::Chinese  => "[1页→]",
        }
    }

    // spread_offset_on / spread_aligned は廃止（ずれ状態はビューアーツールバーの
    // OffsetIndicator が文言なしの「0 / ←1 / 1→」で表示する。toolbar.rs 参照）

    pub fn spread_save_toggle_label(self) -> &'static str {
        match self {
            Lang::Japanese => "見開き設定保存状態",
            Lang::English  => "Save spread state",
            Lang::Chinese  => "保存双页设置",
        }
    }

    pub fn spread_save_overwrite_label(self) -> &'static str {
        match self {
            Lang::Japanese => "現在の見開き設定で上書き保存",
            Lang::English  => "Overwrite with current spread state",
            Lang::Chinese  => "用当前双页设置覆盖保存",
        }
    }

    pub fn sort_save_toggle_label(self) -> &'static str {
        match self {
            Lang::Japanese => "現在のソート条件を保存する",
            Lang::English  => "Save current sort settings",
            Lang::Chinese  => "保存当前排序条件",
        }
    }

    pub fn sort_save_new_label(self) -> &'static str {
        match self {
            Lang::Japanese => "新しい保存値",
            Lang::English  => "New saved value",
            Lang::Chinese  => "新的保存值",
        }
    }

    pub fn sort_save_changed_label(self) -> &'static str {
        match self {
            Lang::Japanese => "変更あり",
            Lang::English  => "changed",
            Lang::Chinese  => "有更改",
        }
    }

    pub fn bookmark_save_toggle_label(self) -> &'static str {
        match self {
            Lang::Japanese => "しおりを保存する",
            Lang::English  => "Save bookmark",
            Lang::Chinese  => "保存书签",
        }
    }

    pub fn rating_unset_button(self) -> &'static str {
        match self {
            Lang::Japanese => "未評価にする",
            Lang::English  => "Clear rating",
            Lang::Chinese  => "设为未评价",
        }
    }

    /// ビューアーbarの採点UI: 未評価時の点数欄の表示。
    pub fn rating_bar_unset(self) -> &'static str {
        match self {
            Lang::Japanese => "未評価",
            Lang::English  => "Unrated",
            Lang::Chinese  => "未评价",
        }
    }

    /// ビューアーbarの[-][+]ボタンのツールチップ。
    pub fn rating_bar_step_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "評価を0.5ずつ増減（巻末の評価と同じ値）",
            Lang::English  => "Change rating by 0.5 (same value as the end-of-book rating)",
            Lang::Chinese  => "评价增减0.5（与书末评价同步）",
        }
    }

    pub fn toast_rating_cleared(self) -> &'static str {
        match self {
            Lang::Japanese => "未評価として登録しなおしました",
            Lang::English  => "Rating cleared",
            Lang::Chinese  => "已重新登记为未评价",
        }
    }

    pub fn thumbnail_register_page_label(self) -> &'static str {
        match self {
            Lang::Japanese => "このページをサムネイルとして登録",
            Lang::English  => "Use this page as the thumbnail",
            Lang::Chinese  => "将此页设为缩略图",
        }
    }

    pub fn thumbnail_register_left_half_label(self) -> &'static str {
        match self {
            Lang::Japanese => "表示画像の左側をサムネイル登録",
            Lang::English  => "Use the left half of the displayed image",
            Lang::Chinese  => "将显示图像的左半部分设为缩略图",
        }
    }

    pub fn thumbnail_register_right_half_label(self) -> &'static str {
        match self {
            Lang::Japanese => "表示画像の右側をサムネイル登録",
            Lang::English  => "Use the right half of the displayed image",
            Lang::Chinese  => "将显示图像的右半部分设为缩略图",
        }
    }

    pub fn thumbnail_left_generated_label(self) -> &'static str {
        match self {
            Lang::Japanese => "左側生成画像",
            Lang::English  => "generated from left side",
            Lang::Chinese  => "左侧生成图像",
        }
    }

    pub fn thumbnail_right_generated_label(self) -> &'static str {
        match self {
            Lang::Japanese => "右側生成画像",
            Lang::English  => "generated from right side",
            Lang::Chinese  => "右侧生成图像",
        }
    }

    pub fn thumbnail_current_label(self) -> &'static str {
        match self {
            Lang::Japanese => "現在のサムネイル",
            Lang::English  => "Current thumbnail",
            Lang::Chinese  => "当前缩略图",
        }
    }

    pub fn thumbnail_default_label(self) -> &'static str {
        match self {
            Lang::Japanese => "デフォルト",
            Lang::English  => "Default",
            Lang::Chinese  => "默认",
        }
    }

    pub fn loading(self) -> &'static str {
        match self {
            Lang::Japanese => "読み込み中...",
            Lang::English  => "Loading...",
            Lang::Chinese  => "加载中...",
        }
    }

    pub fn explorer_filter_label(self) -> &'static str {
        match self {
            Lang::Japanese => "フィルタ",
            Lang::English  => "Filter",
            Lang::Chinese  => "过滤",
        }
    }

    pub fn explorer_filter_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名で絞り込み... (* ? [...] 使用可)",
            Lang::English  => "Filter by filename... (* ? [...] supported)",
            Lang::Chinese  => "按文件名筛选...（支持 * ? [...]）",
        }
    }

    pub fn drives(self) -> &'static str {
        match self {
            Lang::Japanese => "ドライブ",
            Lang::English  => "Drives",
            Lang::Chinese  => "驱动器",
        }
    }

    /// ビューアー右クリックメニュー「スライドショー」チェックボックス。
    /// チェック済み = 実行中。文言自体は状態に関わらず固定（チェック状態で表現する）。
    pub fn slideshow_toggle_label(self) -> &'static str {
        match self {
            Lang::Japanese => "スライドショー",
            Lang::English  => "Slideshow",
            Lang::Chinese  => "幻灯片放映",
        }
    }

    /// ビューアー右クリックメニュー「お気に入りに追加」。ダイアログを介さず、
    /// 現在のアーカイブ（生ファイル表示中はそのファイル自身）を未整理のお気に入りへ
    /// 即登録するワンアクション項目。フォルダ選択等の詳細設定はエクスプローラー部の
    /// [`favorite_detail_menu`](Self::favorite_detail_menu) に委ねる。
    pub fn favorite_quick_add_label(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入りに追加",
            Lang::English  => "Add to Favorites",
            Lang::Chinese  => "添加到收藏",
        }
    }

    /// favorite_quick_add_label 実行後のトースト: 未整理のお気に入りへ新規登録できた。
    pub fn favorite_quick_add_toast_success(self) -> &'static str {
        match self {
            Lang::Japanese => "現在のアーカイブを未分類のお気に入りフォルダに追加しました",
            Lang::English  => "Added the current archive to the unsorted favorites folder",
            Lang::Chinese  => "已将当前压缩包添加到未分类收藏夹",
        }
    }

    /// favorite_quick_add_label 実行時のトースト: 既にお気に入り登録済み（フォルダ割当済み含む）だった。
    pub fn favorite_quick_add_toast_already(self) -> &'static str {
        match self {
            Lang::Japanese => "既にお気に入りフォルダに登録済みです",
            Lang::English  => "Already registered in a favorites folder",
            Lang::Chinese  => "已在收藏夹中登记",
        }
    }

    /// favorite_quick_add_label 実行時のトースト: DB未接続等で登録できなかった。
    pub fn favorite_quick_add_toast_error(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入り登録に失敗しました",
            Lang::English  => "Failed to add to favorites",
            Lang::Chinese  => "添加收藏失败",
        }
    }

    pub fn favorite_detail_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入り詳細設定",
            Lang::English  => "Favorite Details...",
            Lang::Chinese  => "收藏详细设置",
        }
    }

    pub fn favorite_detail_menu_bulk(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("お気に入り詳細設定 ({count}件)"),
            Lang::English  => format!("Favorite Details... ({count} items)"),
            Lang::Chinese  => format!("收藏详细设置（{count} 项）"),
        }
    }

    /// エクスプローラー部アイテムカード右クリックメニュー「現在のフォルダを開く」
    /// （OS標準ファイラーで現在表示中ディレクトリ=PWDを開く）
    pub fn explorer_open_folder_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "現在のフォルダをファイラーで開く",
            Lang::English  => "Open Current Folder in File Manager",
            Lang::Chinese  => "在文件管理器中打开当前文件夹",
        }
    }

    /// ファイルカード右クリック「選択した項目を維持したままファイラーで開く」
    pub fn reveal_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "選択した項目を維持したままファイラーで開く",
            Lang::English  => "Open in File Manager with Selection Kept",
            Lang::Chinese  => "保持选中项并在文件管理器中打开",
        }
    }

    /// 項目の下に出す赤字（グレーアウトの理由）
    pub fn reveal_over_limit(self, max: usize) -> String {
        match self {
            Lang::Japanese => format!("{max}フォルダを超えています"),
            Lang::English  => format!("Exceeds {max} folders"),
            Lang::Chinese  => format!("超过{max}个文件夹"),
        }
    }

    /// 項目の下に出す黄字（ネットワークパスはリストから除いて実行する）
    pub fn reveal_network_excluded(self) -> &'static str {
        match self {
            Lang::Japanese => "ネットワーク項目は除外されます",
            Lang::English  => "Network items will be excluded",
            Lang::Chinese  => "网络项目将被排除",
        }
    }

    pub fn reveal_dialog_title(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイラーで開く",
            Lang::English  => "Open in File Manager",
            Lang::Chinese  => "在文件管理器中打开",
        }
    }

    pub fn reveal_dialog_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "開く",
            Lang::English  => "Open",
            Lang::Chinese  => "打开",
        }
    }

    pub fn reveal_choice_selection(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("複数選択した項目を開く（{count}件）"),
            Lang::English  => format!("Open the selected items ({count})"),
            Lang::Chinese  => format!("打开多选的项目（{count}个）"),
        }
    }

    pub fn reveal_choice_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "ホバーした単体のファイルを開く",
            Lang::English  => "Open only the hovered file",
            Lang::Chinese  => "仅打开悬停的单个文件",
        }
    }

    /// 選択を依頼できず親フォルダだけ開いたときのトースト
    pub fn reveal_toast_folder_only(self, folders: usize) -> String {
        match self {
            Lang::Japanese => format!("選択状態にできなかったため、親フォルダのみ展開しました（{folders}フォルダ）"),
            Lang::English  => format!("Could not select the items; opened the parent folder only ({folders})"),
            Lang::Chinese  => format!("无法选中项目，仅打开了父文件夹（{folders}个）"),
        }
    }

    pub fn reveal_toast_failed(self, folders: usize) -> String {
        match self {
            Lang::Japanese => format!("開けないフォルダがありました（{folders}フォルダ）"),
            Lang::English  => format!("Some folders could not be opened ({folders})"),
            Lang::Chinese  => format!("有文件夹无法打开（{folders}个）"),
        }
    }

    /// お気に入り/検索結果のファイルカード右クリック「このファイルの親フォルダを開く」
    pub fn explorer_open_parent_folder_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルの親フォルダを開く",
            Lang::English  => "Open This File's Parent Folder",
            Lang::Chinese  => "打开此文件的父文件夹",
        }
    }

    /// フォルダカード/ツリー行の右クリック「このフォルダを開く」
    /// （OS標準ファイラーで、右クリックしたフォルダ自身を開く）
    pub fn explorer_open_this_folder_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "このフォルダをファイラーで開く",
            Lang::English  => "Open This Folder in File Manager",
            Lang::Chinese  => "在文件管理器中打开此文件夹",
        }
    }

    pub fn favorite_detail_common_only_note(self) -> &'static str {
        match self {
            Lang::Japanese => "※共通のお気に入り以外は省略しています",
            Lang::English  => "* Folders not shared by all selected files are omitted",
            Lang::Chinese  => "※未显示所选文件不共有的收藏夹",
        }
    }

    /// エクスプローラー部アイテムカード右クリックメニュー「ソート条件」（単一選択時）
    pub fn sort_condition_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "ソート条件...",
            Lang::English  => "Sort Condition...",
            Lang::Chinese  => "排序条件...",
        }
    }

    pub fn sort_condition_menu_bulk(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("ソート条件... ({count}件)"),
            Lang::English  => format!("Sort Condition... ({count} items)"),
            Lang::Chinese  => format!("排序条件...（{count} 项）"),
        }
    }

    pub fn sort_condition_dialog_title(self) -> &'static str {
        match self {
            Lang::Japanese => "ソート条件の変更",
            Lang::English  => "Change Sort Condition",
            Lang::Chinese  => "更改排序条件",
        }
    }

    /// ソート条件ダイアログ: 保存済みソート条件を未定義に戻すボタン
    pub fn sort_condition_clear_button(self) -> &'static str {
        match self {
            Lang::Japanese => "未定義に戻す",
            Lang::English  => "Reset to undefined",
            Lang::Chinese  => "恢复为未定义",
        }
    }

    /// 未定義に戻す確認ダイアログ: 実行ボタン
    pub fn sort_condition_clear_execute(self) -> &'static str {
        match self {
            Lang::Japanese => "未定義に戻す",
            Lang::English  => "Reset",
            Lang::Chinese  => "恢复",
        }
    }

    /// 未定義に戻す確認ダイアログ: 本文
    pub fn sort_condition_clear_confirm(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("{count}件の保存済みソート条件を未定義に戻します。よろしいですか？"),
            Lang::English  => format!("Reset the saved sort condition of {count} file(s) to undefined?"),
            Lang::Chinese  => format!("将 {count} 个文件已保存的排序条件恢复为未定义。确定吗？"),
        }
    }

    /// 未定義に戻す確認ダイアログ: 注意書き
    pub fn sort_condition_clear_note(self) -> &'static str {
        match self {
            Lang::Japanese => "ビューアーで開いているファイルも解除されます（表示中の並びは変わりません）。",
            Lang::English  => "Files open in the viewer are also reset (the current order stays as is).",
            Lang::Chinese  => "在查看器中打开的文件也会被解除（当前排列不变）。",
        }
    }

    /// ソート条件ダイアログ: 反映時の注意書き
    pub fn sort_condition_apply_note(self) -> &'static str {
        match self {
            Lang::Japanese => "ビューアーで開いているファイルは、閉じるときに開いている側の条件で上書きされることがあります。",
            Lang::English  => "A file open in the viewer may be overwritten with the viewer's own condition when it is closed.",
            Lang::Chinese  => "在查看器中打开的文件，关闭时可能被查看器一侧的条件覆盖。",
        }
    }

    /// エクスプローラー部アイテムカード右クリックメニュー「しおり保存」（単一選択時）
    pub fn bookmark_setting_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "しおり保存...",
            Lang::English  => "Bookmark Setting...",
            Lang::Chinese  => "书签设置...",
        }
    }

    pub fn bookmark_setting_menu_bulk(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("しおり保存... ({count}件)"),
            Lang::English  => format!("Bookmark Setting... ({count} items)"),
            Lang::Chinese  => format!("书签设置...（{count} 项）"),
        }
    }

    pub fn bookmark_setting_dialog_title(self) -> &'static str {
        match self {
            Lang::Japanese => "しおり保存設定の変更",
            Lang::English  => "Change Bookmark Setting",
            Lang::Chinese  => "更改书签设置",
        }
    }

    /// エクスプローラー部アイテムカード右クリックメニュー「見開き設定」（単一選択時）
    pub fn spread_setting_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "見開き設定...",
            Lang::English  => "Spread Setting...",
            Lang::Chinese  => "双页设置...",
        }
    }

    pub fn spread_setting_menu_bulk(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("見開き設定... ({count}件)"),
            Lang::English  => format!("Spread Setting... ({count} items)"),
            Lang::Chinese  => format!("双页设置...（{count} 项）"),
        }
    }

    pub fn spread_setting_dialog_title(self) -> &'static str {
        match self {
            Lang::Japanese => "見開き設定の変更",
            Lang::English  => "Change Spread Setting",
            Lang::Chinese  => "更改双页设置",
        }
    }

    pub fn spread_mode_single_label(self) -> &'static str {
        match self {
            Lang::Japanese => "単ページ",
            Lang::English  => "Single Page",
            Lang::Chinese  => "单页",
        }
    }

    pub fn spread_mode_right_label(self) -> &'static str {
        match self {
            Lang::Japanese => "右綴じ",
            Lang::English  => "Right Bind",
            Lang::Chinese  => "右装订",
        }
    }

    pub fn spread_mode_left_label(self) -> &'static str {
        match self {
            Lang::Japanese => "左綴じ",
            Lang::English  => "Left Bind",
            Lang::Chinese  => "左装订",
        }
    }

    pub fn spread_offset_virtual_first_label(self) -> &'static str {
        match self {
            Lang::Japanese => "1ページ目を単ページとして開く",
            Lang::English  => "Open page 1 alone",
            Lang::Chinese  => "第1页单独显示",
        }
    }

    pub fn spread_offset_no_virtual_label(self) -> &'static str {
        match self {
            Lang::Japanese => "最初から見開きページとして開く",
            Lang::English  => "Pair pages from page 1",
            Lang::Chinese  => "从第1页开始双页显示",
        }
    }

    /// エクスプローラー部アイテムカード右クリックメニュー「スコアの設定」（単一選択時）
    pub fn rating_setting_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "スコアの設定...",
            Lang::English  => "Score Setting...",
            Lang::Chinese  => "评分设置...",
        }
    }

    pub fn rating_setting_menu_bulk(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("スコアの設定... ({count}件)"),
            Lang::English  => format!("Score Setting... ({count} items)"),
            Lang::Chinese  => format!("评分设置...（{count} 项）"),
        }
    }

    pub fn rating_setting_dialog_title(self) -> &'static str {
        match self {
            Lang::Japanese => "スコアの変更",
            Lang::English  => "Change Score",
            Lang::Chinese  => "更改评分",
        }
    }

    /// スコア設定ダイアログのラジオボタン1個分のラベル。
    /// `half`=0で「未評価」、1..=10で☆0.5〜☆5.0（`archive_rating`のrating_halfと同じ値域）。
    pub fn rating_radio_label(self, half: u8) -> String {
        if half == 0 {
            return match self {
                Lang::Japanese => "未評価".to_string(),
                Lang::English  => "Unrated".to_string(),
                Lang::Chinese  => "未评价".to_string(),
            };
        }
        let whole = half / 2;
        let num = if half % 2 == 0 { format!("{whole}") } else { format!("{whole}.5") };
        format!("★{num}")
    }

    /// スコア設定ダイアログ「変更前のスコア：」の見出し
    pub fn rating_setting_before_label(self) -> &'static str {
        match self {
            Lang::Japanese => "変更前のスコア：",
            Lang::English  => "Current score: ",
            Lang::Chinese  => "当前评分：",
        }
    }

    /// スコア設定ダイアログ: 複数選択時、変更前のスコアを表示しない旨の文言
    pub fn rating_setting_before_multi(self) -> &'static str {
        match self {
            Lang::Japanese => "複数選択のため表示無し",
            Lang::English  => "Not shown (multiple selection)",
            Lang::Chinese  => "多选时不显示",
        }
    }

    /// 一括設定変更ダイアログ（ソート条件/しおり保存/見開き設定）共通の反映ボタン
    pub fn bulk_setting_apply_button(self) -> &'static str {
        match self {
            Lang::Japanese => "反映",
            Lang::English  => "Apply",
            Lang::Chinese  => "应用",
        }
    }

    /// 一括設定変更: 右クリック対象を対象外フィルタ後、0件になった時のトースト
    pub fn bulk_setting_no_target_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "対象となるファイルがありません",
            Lang::English  => "No files are eligible for this setting",
            Lang::Chinese  => "没有符合条件的文件",
        }
    }

    /// 一括設定変更: 反映完了後、正常終了件数のトースト1行目
    pub fn bulk_setting_success_toast(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("{count}件のファイルに対して設定を行いました"),
            Lang::English  => format!("Applied the setting to {count} file(s)"),
            Lang::Chinese  => format!("已对 {count} 个文件应用设置"),
        }
    }

    /// 一括設定変更: 反映に失敗したファイル1件ごとのトースト行
    pub fn bulk_setting_failure_toast(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("ファイル名:{name} において設定が反映できませんでした"),
            Lang::English  => format!("Failed to apply the setting to: {name}"),
            Lang::Chinese  => format!("无法对以下文件应用设置：{name}"),
        }
    }

    /// 一括設定変更: 異常件数が表示上限を超えた時の集約行（11行目）
    pub fn bulk_setting_failure_overflow_toast(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("他{count}件で異常終了"),
            Lang::English  => format!("and {count} more failed"),
            Lang::Chinese  => format!("另有 {count} 个文件失败"),
        }
    }

    pub fn file_detail_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル詳細",
            Lang::English  => "File Details...",
            Lang::Chinese  => "文件详细信息",
        }
    }

    pub fn file_detail_dialog_title(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル詳細",
            Lang::English  => "File Details",
            Lang::Chinese  => "文件详细信息",
        }
    }

    pub fn file_detail_entry_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名:",
            Lang::English  => "File:",
            Lang::Chinese  => "文件名:",
        }
    }

    pub fn file_detail_entry_right_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名（右ページ）:",
            Lang::English  => "File (right page):",
            Lang::Chinese  => "文件名（右页）:",
        }
    }

    pub fn file_detail_entry_left_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名（左ページ）:",
            Lang::English  => "File (left page):",
            Lang::Chinese  => "文件名（左页）:",
        }
    }

    pub fn file_detail_archive_label(self) -> &'static str {
        match self {
            Lang::Japanese => "アーカイブファイル名:",
            Lang::English  => "Archive:",
            Lang::Chinese  => "压缩包文件名:",
        }
    }

    pub fn file_detail_close(self) -> &'static str {
        match self {
            Lang::Japanese => "閉じる",
            Lang::English  => "Close",
            Lang::Chinese  => "关闭",
        }
    }

    pub fn favorite_overwrite_confirm_title(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入り一括設定の確認",
            Lang::English  => "Confirm Bulk Favorite Update",
            Lang::Chinese  => "确认批量收藏设置",
        }
    }

    pub fn favorite_overwrite_confirm_message(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("選択した{count}件の既存のお気に入り設定は上書きされます。よろしいですか？"),
            Lang::English  => format!("The existing favorite settings for the selected {count} item(s) will be overwritten. Continue?"),
            Lang::Chinese  => format!("所选 {count} 项现有的收藏设置将被覆盖。确定继续吗？"),
        }
    }

    pub fn favorite_overwrite_confirm_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "上書きする",
            Lang::English  => "Overwrite",
            Lang::Chinese  => "覆盖",
        }
    }

    pub fn favorite_detail_dialog_title(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入り詳細設定",
            Lang::English  => "Favorite Details",
            Lang::Chinese  => "收藏详细设置",
        }
    }

    pub fn favorite_detail_enable_checkbox(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルをお気に入りに登録する",
            Lang::English  => "Add this file to favorites",
            Lang::Chinese  => "将此文件加入收藏",
        }
    }

    pub fn favorite_detail_available_label(self) -> &'static str {
        match self {
            Lang::Japanese => "定義済みお気に入りフォルダ",
            Lang::English  => "Available Folders",
            Lang::Chinese  => "已定义的收藏夹",
        }
    }

    pub fn favorite_detail_assigned_label(self) -> &'static str {
        match self {
            Lang::Japanese => "登録先",
            Lang::English  => "Assigned To",
            Lang::Chinese  => "已加入",
        }
    }

    pub fn network_checking_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "ネットワーク接続を確認しています...",
            Lang::English  => "Checking network connection...",
            Lang::Chinese  => "正在检查网络连接...",
        }
    }

    pub fn favorite_view_header_unsorted(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入り: 未整理",
            Lang::English  => "Favorites: Unsorted",
            Lang::Chinese  => "收藏：未整理",
        }
    }

    pub fn favorite_view_header_folder(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("お気に入り: {name}"),
            Lang::English  => format!("Favorites: {name}"),
            Lang::Chinese  => format!("收藏：{name}"),
        }
    }

    pub fn folder_tab_real(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダ",
            Lang::English  => "Folders",
            Lang::Chinese  => "文件夹",
        }
    }

    pub fn folder_tab_favorites(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入り",
            Lang::English  => "Favorites",
            Lang::Chinese  => "收藏夹",
        }
    }

    pub fn folder_tab_search(self) -> &'static str {
        match self {
            Lang::Japanese => "検索",
            Lang::English  => "Search",
            Lang::Chinese  => "搜索",
        }
    }

    pub fn folder_tab_virtual(self) -> &'static str {
        match self {
            Lang::Japanese => "仮想フォルダ",
            Lang::English  => "Virtual Folders",
            Lang::Chinese  => "虚拟文件夹",
        }
    }

    pub fn folder_tab_tag_search(self) -> &'static str {
        match self {
            Lang::Japanese => "タグ検索",
            Lang::English  => "Tag Search",
            Lang::Chinese  => "标签搜索",
        }
    }

    /// タグ検索タブ左ペイン上部の操作ヒント
    pub fn tag_search_left_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "タグをクリックで有効／無効です。ORは有効タグのどれかを持つファイル、ANDは全てを持つファイルを探します。",
            Lang::English  => "Click a tag to enable or disable it. OR finds files with any enabled tag; AND finds files with every enabled tag.",
            Lang::Chinese  => "点击标签以启用或禁用。“或”查找具有任一已启用标签的文件，“且”查找同时具有所有已启用标签的文件。",
        }
    }

    /// タグ検索タブ左ペイン: 単一選択カテゴリの「S」マークのホバー説明（ANDのときだけ出る）
    pub fn tag_search_single_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "単一選択のカテゴリです。ANDのときは同時に1つだけ有効にできます（ORでは複数可）。",
            Lang::English  => "Single-select category. In AND mode only one tag can be enabled at a time (OR allows several).",
            Lang::Chinese  => "单选类别。“且”模式下同一时间只能启用一个标签（“或”模式可多选）。",
        }
    }

    pub fn tag_search_mode_or(self) -> &'static str {
        match self {
            Lang::Japanese => "OR（どれか）",
            Lang::English  => "OR (any)",
            Lang::Chinese  => "或（任一）",
        }
    }

    pub fn tag_search_mode_and(self) -> &'static str {
        match self {
            Lang::Japanese => "AND（すべて）",
            Lang::English  => "AND (all)",
            Lang::Chinese  => "且（全部）",
        }
    }

    pub fn tag_search_clear(self) -> &'static str {
        match self {
            Lang::Japanese => "クリア",
            Lang::English  => "Clear",
            Lang::Chinese  => "清除",
        }
    }

    pub fn tag_search_filter_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "タグ要素を絞り込み…",
            Lang::English  => "Filter tags…",
            Lang::Chinese  => "筛选标签…",
        }
    }

    pub fn tag_search_active_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "有効なタグ",
            Lang::English  => "Enabled tags",
            Lang::Chinese  => "已启用的标签",
        }
    }

    pub fn tag_search_active_none(self) -> &'static str {
        match self {
            Lang::Japanese => "未選択",
            Lang::English  => "None selected",
            Lang::Chinese  => "未选择",
        }
    }

    pub fn tag_search_no_match(self) -> &'static str {
        match self {
            Lang::Japanese => "該当する要素がありません",
            Lang::English  => "No matching tags",
            Lang::Chinese  => "没有匹配的标签",
        }
    }

    /// タグ検索タブ中央: 有効タグが1つも無いときのガイド
    pub fn tag_search_center_guide(self) -> &'static str {
        match self {
            Lang::Japanese => "左のタグを選ぶと、該当するファイルがここに表示されます。",
            Lang::English  => "Pick tags on the left and the matching files will appear here.",
            Lang::Chinese  => "在左侧选择标签后，匹配的文件会显示在这里。",
        }
    }

    /// タグ検索タブ中央の見出し: ヒット件数。走査中はその旨、確認できないファイルがあれば件数を添える。
    pub fn tag_search_header(self, hits: usize, running: bool, unconfirmed: usize) -> String {
        let mut s = match self {
            Lang::Japanese => format!("{hits}件"),
            Lang::English  => format!("{hits} files"),
            Lang::Chinese  => format!("{hits}个文件"),
        };
        if running {
            s.push_str(match self {
                Lang::Japanese => "（検索中…）",
                Lang::English  => " (searching…)",
                Lang::Chinese  => "（搜索中…）",
            });
        }
        if unconfirmed > 0 {
            s.push_str(&match self {
                Lang::Japanese => format!("　確認できないファイルが別に{unconfirmed}件あります"),
                Lang::English  => format!("  {unconfirmed} more files could not be confirmed"),
                Lang::Chinese  => format!("  另有{unconfirmed}个文件无法确认"),
            });
        }
        s
    }

    pub fn virtual_real_tree_title(self) -> &'static str {
        match self {
            Lang::Japanese => "実ツリー",
            Lang::English  => "Real Tree",
            Lang::Chinese  => "实际目录树",
        }
    }

    pub fn virtual_grip_open(self) -> &'static str {
        match self {
            Lang::Japanese => "実ツリーを開く",
            Lang::English  => "Open real tree",
            Lang::Chinese  => "打开实际目录树",
        }
    }

    pub fn virtual_grip_close(self) -> &'static str {
        match self {
            Lang::Japanese => "実ツリーを閉じる",
            Lang::English  => "Close real tree",
            Lang::Chinese  => "关闭实际目录树",
        }
    }

    pub fn virtual_menu_register(self) -> &'static str {
        match self {
            Lang::Japanese => "実フォルダ登録",
            Lang::English  => "Register Real Folder",
            Lang::Chinese  => "登记实际文件夹",
        }
    }

    pub fn virtual_menu_register_subs(self) -> &'static str {
        match self {
            Lang::Japanese => "実パスのサブフォルダを一括登録",
            Lang::English  => "Register Subfolders of Real Path",
            Lang::Chinese  => "批量登记实际路径的子文件夹",
        }
    }

    pub fn virtual_menu_sync(self) -> &'static str {
        match self {
            Lang::Japanese => "実ツリーと同期",
            Lang::English  => "Sync Real Tree View",
            Lang::Chinese  => "同步实际目录树",
        }
    }

    pub fn virtual_menu_open_in_folders(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダタブで開く",
            Lang::English  => "Open in Folders Tab",
            Lang::Chinese  => "在文件夹标签中打开",
        }
    }

    pub fn virtual_open_no_drive(self) -> &'static str {
        match self {
            Lang::Japanese => "このフォルダを含むドライブが見つからないため、ツリーには表示されません",
            Lang::English  => "No drive contains this folder, so it isn't shown in the tree",
            Lang::Chinese  => "找不到包含该文件夹的驱动器，树中无法显示",
        }
    }

    pub fn virtual_sync_drive_switched(self, drive: &str) -> String {
        match self {
            Lang::Japanese => format!("実ツリーを別のドライブ（{drive}）に切り替えました"),
            Lang::English  => format!("Switched the real tree to another drive ({drive})"),
            Lang::Chinese  => format!("已将实际目录树切换到另一个驱动器（{drive}）"),
        }
    }

    pub fn virtual_sync_no_drive(self) -> &'static str {
        match self {
            Lang::Japanese => "同期できません：このフォルダを含むドライブが見つかりません",
            Lang::English  => "Can't sync: no drive contains this folder",
            Lang::Chinese  => "无法同步：找不到包含该文件夹的驱动器",
        }
    }

    pub fn virtual_tree_hidden_on_path(self) -> &'static str {
        match self {
            Lang::Japanese => "経路に隠しフォルダがあるため、ツリー上では見えません（隠しフォルダ表示をONにすると見えます）",
            Lang::English  => "A hidden folder on the path keeps it out of view (turn on \"show hidden folders\")",
            Lang::Chinese  => "路径含隐藏文件夹，树中不可见（开启显示隐藏文件夹后可见）",
        }
    }

    pub fn virtual_tree_path_not_found(self) -> &'static str {
        match self {
            Lang::Japanese => "ツリー上で場所が見つからず、途中まで展開しました",
            Lang::English  => "Path not found in the tree; expanded as far as possible",
            Lang::Chinese  => "在树中找不到该路径，已展开到可达处",
        }
    }

    pub fn virtual_folder_unreachable(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダに到達できません（リンク切れ・未接続）",
            Lang::English  => "Folder is unreachable (broken link or disconnected)",
            Lang::Chinese  => "无法访问该文件夹（链接失效或未连接）",
        }
    }

    pub fn tree_sort_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "ソート条件設定",
            Lang::English  => "Sort Settings",
            Lang::Chinese  => "排序设置",
        }
    }

    pub fn tree_sort_title(self) -> &'static str {
        match self {
            Lang::Japanese => "ソート条件設定",
            Lang::English  => "Sort Settings",
            Lang::Chinese  => "排序设置",
        }
    }

    pub fn tree_sort_target_virtual(self) -> &'static str {
        match self {
            Lang::Japanese => "仮想ツリーの並び順",
            Lang::English  => "Order of the virtual tree",
            Lang::Chinese  => "虚拟树的排列顺序",
        }
    }

    pub fn tree_sort_target_real(self) -> &'static str {
        match self {
            Lang::Japanese => "実ツリーの並び順",
            Lang::English  => "Order of the real folder tree",
            Lang::Chinese  => "实际文件夹树的排列顺序",
        }
    }

    pub fn tree_sort_registration(self) -> &'static str {
        match self {
            Lang::Japanese => "登録順",
            Lang::English  => "Registration",
            Lang::Chinese  => "登记顺序",
        }
    }

    pub fn virtual_menu_rename(self) -> &'static str {
        match self {
            Lang::Japanese => "名前を変更",
            Lang::English  => "Rename",
            Lang::Chinese  => "重命名",
        }
    }

    pub fn virtual_rename_title(self) -> &'static str {
        match self {
            Lang::Japanese => "仮想フォルダ名の変更",
            Lang::English  => "Rename Virtual Folder",
            Lang::Chinese  => "重命名虚拟文件夹",
        }
    }

    pub fn virtual_rename_prompt(self) -> &'static str {
        match self {
            Lang::Japanese => "新しい名前（実フォルダ名は変わりません）",
            Lang::English  => "New name (the real folder name is not changed)",
            Lang::Chinese  => "新名称（不会更改实际文件夹名称）",
        }
    }

    pub fn virtual_menu_delete(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダ削除",
            Lang::English  => "Delete Folder",
            Lang::Chinese  => "删除文件夹",
        }
    }

    pub fn virtual_menu_add_from_real(self) -> &'static str {
        match self {
            Lang::Japanese => "仮想フォルダに追加する",
            Lang::English  => "Add to Virtual Folder",
            Lang::Chinese  => "添加到虚拟文件夹",
        }
    }

    pub fn virtual_picker_title_real(self) -> &'static str {
        match self {
            Lang::Japanese => "登録したいフォルダをダブルクリックで確定",
            Lang::English  => "Double-click the folder to register",
            Lang::Chinese  => "双击要登记的文件夹以确认",
        }
    }

    pub fn virtual_picker_title_dest(self) -> &'static str {
        match self {
            Lang::Japanese => "追加先の仮想フォルダをダブルクリックで確定",
            Lang::English  => "Double-click the destination virtual folder",
            Lang::Chinese  => "双击目标虚拟文件夹以确认",
        }
    }

    pub fn virtual_confirm_title(self) -> &'static str {
        match self {
            Lang::Japanese => "登録の確認",
            Lang::English  => "Confirm Registration",
            Lang::Chinese  => "确认登记",
        }
    }

    pub fn virtual_confirm_body(self) -> &'static str {
        match self {
            Lang::Japanese => "次のフォルダを仮想フォルダに登録します",
            Lang::English  => "The following folder will be registered as a virtual folder",
            Lang::Chinese  => "将把以下文件夹登记为虚拟文件夹",
        }
    }

    pub fn virtual_confirm_path(self, path: &str) -> String {
        match self {
            Lang::Japanese => format!("登録パス: {path}"),
            Lang::English  => format!("Path: {path}"),
            Lang::Chinese  => format!("登记路径：{path}"),
        }
    }

    pub fn virtual_confirm_dest(self, dest: &str) -> String {
        match self {
            Lang::Japanese => format!("登録先: {dest}"),
            Lang::English  => format!("Destination: {dest}"),
            Lang::Chinese  => format!("登记位置：{dest}"),
        }
    }

    pub fn virtual_delete_title(self) -> &'static str {
        match self {
            Lang::Japanese => "仮想フォルダの削除",
            Lang::English  => "Delete Virtual Folder",
            Lang::Chinese  => "删除虚拟文件夹",
        }
    }

    pub fn virtual_delete_path(self, path: &str) -> String {
        match self {
            Lang::Japanese => format!("削除する仮想パス: {path}"),
            Lang::English  => format!("Virtual path to delete: {path}"),
            Lang::Chinese  => format!("要删除的虚拟路径：{path}"),
        }
    }

    pub fn virtual_delete_descendants(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("配下 {count} 件のフォルダも削除されます"),
            Lang::English  => format!("{count} sub-folder(s) will also be deleted"),
            Lang::Chinese  => format!("其下 {count} 个文件夹也将被删除"),
        }
    }

    pub fn virtual_delete_real_untouched(self) -> &'static str {
        match self {
            Lang::Japanese => "実フォルダには影響しません",
            Lang::English  => "Real folders are not affected",
            Lang::Chinese  => "不会影响实际文件夹",
        }
    }

    /// 中央部の表示モード切替ボタン（カード／リスト／一覧）
    pub fn view_mode_card_label(self) -> &'static str {
        match self {
            Lang::Japanese => "カード",
            Lang::English  => "Cards",
            Lang::Chinese  => "卡片",
        }
    }

    /// 詳細モードの切替ボタン。
    pub fn view_mode_detail_label(self) -> &'static str {
        match self {
            Lang::Japanese => "詳細",
            Lang::English  => "Detail",
            Lang::Chinese  => "详情",
        }
    }

    /// 詳細モードの右上ペインの見出し。`pages` はページ数。
    pub fn detail_mode_pages_header(self, pages: usize) -> String {
        match self {
            Lang::Japanese => format!("アーカイブ内 {pages}ページ・並び順はビューアーと同じ"),
            Lang::English  => format!("Inside the archive: {pages} pages, in the viewer's order"),
            Lang::Chinese  => format!("档案内 {pages}页・顺序与阅读器相同"),
        }
    }

    /// タグ表示（編集モードOFF）の表示切り替え [簡易][詳細] と、詳細で選んでいる要素が無いカテゴリ。
    pub fn tag_view_simple(self) -> &'static str {
        match self {
            Lang::Japanese => "簡易",
            Lang::English  => "Simple",
            Lang::Chinese  => "简易",
        }
    }

    pub fn tag_view_detailed(self) -> &'static str {
        match self {
            Lang::Japanese => "詳細",
            Lang::English  => "Detailed",
            Lang::Chinese  => "详细",
        }
    }

    /// 詳細表示のカテゴリ行のスイッチ（「簡易」で出すか）。
    pub fn tag_view_category_shown(self) -> &'static str {
        match self {
            Lang::Japanese => "表示",
            Lang::English  => "Shown",
            Lang::Chinese  => "显示",
        }
    }

    pub fn tag_view_category_hidden(self) -> &'static str {
        match self {
            Lang::Japanese => "非表示",
            Lang::English  => "Hidden",
            Lang::Chinese  => "隐藏",
        }
    }

    pub fn tag_view_category_switch_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "押すたびに切り替わる。非表示にしたカテゴリのタグは「簡易」で出さない（全ファイル共通で保存）。\n\
                              詳細と編集モードには影響しない。カテゴリ名を変えると表示に戻る。",
            Lang::English  => "Click to switch. Tags of hidden categories are not shown in Simple view (saved for all files).\n\
                              Detailed view and edit mode are not affected. Renaming the category shows it again.",
            Lang::Chinese  => "每次点击切换。隐藏分类的标签在“简易”中不显示（所有文件共用并保存）。\n\
                              不影响详细显示和编辑模式。重命名分类后恢复显示。",
        }
    }

    /// 簡易表示: 選んだタグが全部、非表示のカテゴリに入っているとき。
    pub fn tag_view_no_visible_categories(self) -> &'static str {
        match self {
            Lang::Japanese => "表示するカテゴリがない",
            Lang::English  => "No categories to show",
            Lang::Chinese  => "没有可显示的分类",
        }
    }

    /// 簡易表示: 非表示のカテゴリで隠したタグの数（一覧の下）。
    pub fn tag_view_hidden_count(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("非表示のタグ: {n}件"),
            Lang::English  => format!("Hidden tags: {n}"),
            Lang::Chinese  => format!("已隐藏的标签：{n} 个"),
        }
    }

    pub fn tag_view_no_elements(self) -> &'static str {
        match self {
            Lang::Japanese => "登録要素なし",
            Lang::English  => "No tags set",
            Lang::Chinese  => "无已登记元素",
        }
    }

    /// タグ編集モード: カテゴリの展開／折りたたみボタンのホバー。
    pub fn tag_edit_category_expand(self) -> &'static str {
        match self {
            Lang::Japanese => "展開",
            Lang::English  => "Expand",
            Lang::Chinese  => "展开",
        }
    }

    pub fn tag_edit_category_collapse(self) -> &'static str {
        match self {
            Lang::Japanese => "折りたたむ",
            Lang::English  => "Collapse",
            Lang::Chinese  => "折叠",
        }
    }

    /// タグ編集モードの絞り込み: 入力欄の薄い案内・ボタン・該当なし。
    pub fn tag_edit_filter_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "タグ・カテゴリを絞り込む",
            Lang::English  => "Filter tags / categories",
            Lang::Chinese  => "筛选标签／分类",
        }
    }

    pub fn tag_edit_filter_search(self) -> &'static str {
        match self {
            Lang::Japanese => "検索",
            Lang::English  => "Search",
            Lang::Chinese  => "搜索",
        }
    }

    pub fn tag_edit_filter_clear(self) -> &'static str {
        match self {
            Lang::Japanese => "クリア",
            Lang::English  => "Clear",
            Lang::Chinese  => "清除",
        }
    }

    pub fn tag_edit_filter_no_match(self) -> &'static str {
        match self {
            Lang::Japanese => "該当するタグがない",
            Lang::English  => "No matching tags",
            Lang::Chinese  => "没有匹配的标签",
        }
    }

    /// 詳細モード: 内部サムネの大きさのスライダー。
    pub fn detail_mode_thumb_size_label(self) -> &'static str {
        match self {
            Lang::Japanese => "大きさ",
            Lang::English  => "Size",
            Lang::Chinese  => "大小",
        }
    }

    pub fn detail_mode_thumb_size_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "内部サムネの表示の大きさ。最大はカードのサムネ設定、最小は48px。\n\
                              動かすのをやめて少し経ってから並べ直す。いちばん右にするとカードの設定に追従する。",
            Lang::English  => "Display size of the page thumbnails. The maximum is the card thumbnail setting, the minimum 48 px.\n\
                              The grid is rearranged shortly after you stop moving it. At the far right it follows the card setting.",
            Lang::Chinese  => "内页缩略图的显示大小。最大为卡片缩略图设置，最小为 48px。\n\
                              停止拖动片刻后重新排列。拖到最右侧时跟随卡片设置。",
        }
    }

    /// 詳細モード: 左ペインの移動ボタンのホバー。
    pub fn detail_mode_nav_first(self) -> &'static str {
        match self {
            Lang::Japanese => "先頭へ",
            Lang::English  => "First page",
            Lang::Chinese  => "首页",
        }
    }

    pub fn detail_mode_nav_prev(self) -> &'static str {
        match self {
            Lang::Japanese => "前のページ",
            Lang::English  => "Previous page",
            Lang::Chinese  => "上一页",
        }
    }

    pub fn detail_mode_nav_next(self) -> &'static str {
        match self {
            Lang::Japanese => "次のページ",
            Lang::English  => "Next page",
            Lang::Chinese  => "下一页",
        }
    }

    pub fn detail_mode_nav_last(self) -> &'static str {
        match self {
            Lang::Japanese => "巻末へ",
            Lang::English  => "Last page",
            Lang::Chinese  => "末页",
        }
    }

    /// 詳細モード: 「詳細モードでの閲覧をしおりに反映させない」チェックボックス。
    pub fn detail_mode_ignore_bookmark_label(self) -> &'static str {
        match self {
            Lang::Japanese => "詳細モードでの閲覧をしおりに反映させない",
            Lang::English  => "Keep Detail mode browsing off the bookmark",
            Lang::Chinese  => "详情模式的浏览不反映到书签",
        }
    }

    pub fn detail_mode_ignore_bookmark_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "しおり保存がONのアーカイブだけに効く設定（全ファイル共通で保存）。\n\
                              チェックすると、詳細モードではしおりの位置から始めず、先頭ページから表示する（しおりの印は出る）。\n\
                              詳細モードでの閲覧（セレクターの移動）は、チェックの有無に関係なくしおりを書き換えない。\n\
                              内部サムネのダブルクリックでビューアーを開いた場合はこの設定の対象外。押したページから開き、\n\
                              閉じるときにはビューアーの通常の動きどおりしおりが保存される。",
            Lang::English  => "Applies only to archives with bookmark saving on (one setting for all files).\n\
                              When checked, Detail mode starts from the first page instead of the bookmark (the bookmark mark is still shown).\n\
                              Browsing in Detail mode (moving the selector) never changes the bookmark, checked or not.\n\
                              Opening the viewer by double-clicking a page thumbnail is not affected: it opens at that page,\n\
                              and the viewer saves the bookmark as usual when it closes.",
            Lang::Chinese  => "仅对开启了书签保存的档案生效（所有文件共用此设置）。\n\
                              勾选后，详情模式不从书签位置开始，而是从第一页显示（仍显示书签标记）。\n\
                              无论是否勾选，详情模式中的浏览（移动选择框）都不会改写书签。\n\
                              双击内页缩略图打开阅读器时不受此设置影响：从所点的页面打开，\n\
                              关闭时阅读器照常保存书签。",
        }
    }

    /// 詳細モード: 7z・tar を通し読みしている間（右上の見出しの横）。
    pub fn detail_mode_extracting(self) -> &'static str {
        match self {
            Lang::Japanese => "展開中…",
            Lang::English  => "Extracting…",
            Lang::Chinese  => "解压中…",
        }
    }

    /// 詳細モード: 7z・tar の内部サムネ（まだ作らない）。
    pub fn detail_mode_pages_unsupported(self) -> &'static str {
        match self {
            Lang::Japanese => "7z・tar の内部サムネは未対応",
            Lang::English  => "Page thumbnails of 7z / tar are not supported yet",
            Lang::Chinese  => "暂不支持 7z / tar 的内页缩略图",
        }
    }

    /// 詳細モード: ページ一覧を作れなかった（開けない・画像が無い）。
    pub fn detail_mode_pages_failed(self) -> &'static str {
        match self {
            Lang::Japanese => "ページの読み込みに失敗しました",
            Lang::English  => "Failed to load the pages",
            Lang::Chinese  => "页面加载失败",
        }
    }

    /// 詳細モード: 7z・tar の画像の合計が予算を超えるので、ページを出さない。
    pub fn detail_mode_pages_too_large(self) -> &'static str {
        match self {
            Lang::Japanese => "展開後のサイズが大きすぎるため、ページを表示できません",
            Lang::English  => "Cannot show the pages: the extracted size is too large",
            Lang::Chinese  => "解压后的大小过大，无法显示页面",
        }
    }

    /// ビューアー: 読み込みに失敗したページの場所に出す。
    pub fn viewer_page_failed(self) -> &'static str {
        match self {
            Lang::Japanese => "ページの読み込みに失敗しました",
            Lang::English  => "Failed to load the page",
            Lang::Chinese  => "页面加载失败",
        }
    }

    /// 詳細モード: しおりのページの印。
    pub fn detail_mode_bookmark(self) -> &'static str {
        match self {
            Lang::Japanese => "しおり",
            Lang::English  => "Bookmark",
            Lang::Chinese  => "书签",
        }
    }

    /// 詳細モード: 統合表の項目名。
    pub fn detail_mode_field(self, key: &str) -> &'static str {
        let (ja, en, zh) = match key {
            "title" => ("題名", "Title", "标题"),
            "author" => ("作者", "Author", "作者"),
            "group" => ("グループ", "Group", "社团"),
            "language" => ("言語", "Language", "语言"),
            "pages" => ("ページ数", "Pages", "页数"),
            "rating" => ("評価", "Rating", "评分"),
            "visits" => ("訪問回数", "Visits", "访问次数"),
            "source_rating" => ("公開評価", "Public rating", "公开评分"),
            "mtime" => ("更新日時", "Modified", "修改时间"),
            "size" => ("サイズ", "Size", "大小"),
            "format" => ("形式", "Format", "格式"),
            _ => ("", "", ""),
        };
        match self {
            Lang::Japanese => ja,
            Lang::English  => en,
            Lang::Chinese  => zh,
        }
    }

    /// 詳細モード: 7z・tar のメタ（まだ読まない）。
    pub fn detail_mode_meta_unsupported(self) -> &'static str {
        match self {
            Lang::Japanese => "7z・tar のメタ情報は未対応",
            Lang::English  => "Metadata of 7z / tar is not supported yet",
            Lang::Chinese  => "暂不支持 7z / tar 的元数据",
        }
    }

    /// 詳細モード: 右下ペインの小見出し（原文）。
    pub fn detail_mode_raw_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "メタデータ",
            Lang::English  => "Source text",
            Lang::Chinese  => "原文",
        }
    }

    /// 詳細モード: 境界のツールチップ。
    pub fn detail_mode_splitter_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "ドラッグで大きさを変える／ダブルクリックで既定に戻す",
            Lang::English  => "Drag to resize / double-click to reset",
            Lang::Chinese  => "拖动调整大小／双击恢复默认",
        }
    }

    /// 詳細モード: フォルダ本など対象外のとき。
    pub fn detail_mode_not_applicable(self) -> &'static str {
        match self {
            Lang::Japanese => "N/A（フォルダ本は詳細モードの対象外）",
            Lang::English  => "N/A (folder books are not supported in Detail mode)",
            Lang::Chinese  => "N/A（文件夹本不支持详情模式）",
        }
    }

    /// 詳細モード: アーカイブが未選択のとき。
    pub fn detail_mode_no_selection(self) -> &'static str {
        match self {
            Lang::Japanese => "上の帯でアーカイブを選ぶ",
            Lang::English  => "Pick an archive in the strip above",
            Lang::Chinese  => "在上方的条带中选择档案",
        }
    }

    /// リストボタン。▼ は押すたびにサイズが循環することを示す。`size` は S/M/L、サムネ無しは空文字。
    pub fn view_mode_list_label(self, size: &str) -> String {
        match self {
            Lang::Japanese => format!("▼リスト{size}"),
            Lang::English  => format!("▼List {size}"),
            Lang::Chinese  => format!("▼列表{size}"),
        }
    }

    /// リスト・一覧の列見出し
    pub fn list_col_dup(self) -> &'static str {
        match self {
            Lang::Japanese => "重複",
            Lang::English  => "Dup",
            Lang::Chinese  => "重复",
        }
    }

    pub fn list_col_reveal(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイラー",
            Lang::English  => "Files",
            Lang::Chinese  => "文件管理器",
        }
    }

    /// 「ファイラー」列のボタンのツールチップ
    pub fn list_reveal_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルを選択した状態でファイラーで開く",
            Lang::English  => "Open in the file manager with this file selected",
            Lang::Chinese  => "在文件管理器中打开并选中此文件",
        }
    }

    /// 「詳細」列のバッジ・表示のヒント。`kind` は "XML" / "JSON" / "TXT" / "none"（確認済みで無し）/ "na"（対応外の形式）。
    pub fn list_detail_tip(self, kind: &str) -> &'static str {
        match (kind, self) {
            ("XML", Lang::Japanese) => "ComicInfo.xml を表示",
            ("XML", Lang::English) => "Show ComicInfo.xml",
            ("XML", Lang::Chinese) => "显示 ComicInfo.xml",
            ("JSON", Lang::Japanese) => "meta.json を表示",
            ("JSON", Lang::English) => "Show meta.json",
            ("JSON", Lang::Chinese) => "显示 meta.json",
            ("TXT", Lang::Japanese) => "付属テキスト（nfo・info.txt・readme・zipコメント）を表示",
            ("TXT", Lang::English) => "Show the attached text (nfo, info.txt, readme, zip comment)",
            ("TXT", Lang::Chinese) => "显示附带文本（nfo、info.txt、readme、zip 注释）",
            ("none", Lang::Japanese) => "確認済み：詳細ファイルはありません",
            ("none", Lang::English) => "Checked: no detail files",
            ("none", Lang::Chinese) => "已确认：没有详情文件",
            (_, Lang::Japanese) => "この形式は詳細ファイルの取得に対応していません",
            (_, Lang::English) => "This format does not support reading detail files",
            (_, Lang::Chinese) => "此格式不支持读取详情文件",
        }
    }

    pub fn detail_window_title(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("詳細 - {name}"),
            Lang::English  => format!("Details - {name}"),
            Lang::Chinese  => format!("详情 - {name}"),
        }
    }

    pub fn detail_loading(self) -> &'static str {
        match self {
            Lang::Japanese => "読み込み中…",
            Lang::English  => "Loading…",
            Lang::Chinese  => "加载中…",
        }
    }

    pub fn detail_none(self) -> &'static str {
        match self {
            Lang::Japanese => "表示できる詳細テキストはありません（ファイルが変更・移動された可能性があります）",
            Lang::English  => "No detail text to show (the file may have been changed or moved)",
            Lang::Chinese  => "没有可显示的详细文本（文件可能已被更改或移动）",
        }
    }

    pub fn detail_section_comic_info(self) -> &'static str {
        "ComicInfo.xml"
    }

    /// 付属テキスト（.nfo / info.txt / readme.txt）の見出し
    pub fn detail_section_text(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("テキスト: {name}"),
            Lang::English  => format!("Text: {name}"),
            Lang::Chinese  => format!("文本: {name}"),
        }
    }

    pub fn detail_section_comment(self) -> &'static str {
        match self {
            Lang::Japanese => "zipコメント",
            Lang::English  => "Zip comment",
            Lang::Chinese  => "zip 注释",
        }
    }

    /// meta.json の詳細窓の項目名
    pub fn detail_json_field(self, key: &str) -> &'static str {
        let (ja, en, zh) = match key {
            "title_japanese" => ("タイトル(日)", "Title (JA)", "标题(日)"),
            "title_english" => ("タイトル(英)", "Title (EN)", "标题(英)"),
            "language" => ("言語", "Language", "语言"),
            "category" => ("カテゴリ", "Category", "分类"),
            "artist" => ("作者", "Artist", "作者"),
            "group" => ("グループ", "Group", "社团"),
            "parody" => ("パロディ", "Parody", "原作"),
            "character" => ("キャラクター", "Character", "角色"),
            _ => ("タグ", "Tags", "标签"),
        };
        match self {
            Lang::Japanese => ja,
            Lang::English  => en,
            Lang::Chinese  => zh,
        }
    }

    /// 長すぎる本文を途中で切ったときの注記
    pub fn detail_truncated(self, shown: usize) -> String {
        match self {
            Lang::Japanese => format!("（長いため、先頭の{shown}文字だけ表示しています）"),
            Lang::English  => format!("(Too long: showing only the first {shown} characters)"),
            Lang::Chinese  => format!("（内容过长，仅显示前 {shown} 个字符）"),
        }
    }

    /// ComicInfo.xml のタグ名に対する表示名。未知のタグはタグ名のまま。
    pub fn comic_info_field(self, tag: &str) -> String {
        let (ja, en, zh) = match tag {
            "Title" => ("タイトル", "Title", "标题"),
            "Series" => ("シリーズ", "Series", "系列"),
            "Number" => ("話数", "Number", "编号"),
            "Volume" => ("巻", "Volume", "卷"),
            "Writer" => ("著者", "Writer", "作者"),
            "Penciller" => ("作画", "Penciller", "作画"),
            "Publisher" => ("出版社", "Publisher", "出版社"),
            "Imprint" => ("レーベル", "Imprint", "品牌"),
            "Genre" => ("ジャンル", "Genre", "类型"),
            "Tags" => ("タグ", "Tags", "标签"),
            "Year" => ("年", "Year", "年"),
            "Month" => ("月", "Month", "月"),
            "LanguageISO" => ("言語", "Language", "语言"),
            "PageCount" => ("ページ数(記載値)", "Page count (declared)", "页数（声明值）"),
            "Web" => ("Web", "Web", "网址"),
            "Summary" => ("あらすじ", "Summary", "简介"),
            other => return other.to_string(),
        };
        match self {
            Lang::Japanese => ja,
            Lang::English => en,
            Lang::Chinese => zh,
        }
        .to_string()
    }

    pub fn list_col_name(self) -> &'static str {
        match self {
            Lang::Japanese => "名前",
            Lang::English  => "Name",
            Lang::Chinese  => "名称",
        }
    }

    pub fn list_col_size(self) -> &'static str {
        match self {
            Lang::Japanese => "サイズ",
            Lang::English  => "Size",
            Lang::Chinese  => "大小",
        }
    }

    pub fn list_col_mtime(self) -> &'static str {
        match self {
            Lang::Japanese => "更新日時",
            Lang::English  => "Modified",
            Lang::Chinese  => "修改时间",
        }
    }

    pub fn list_col_rating(self) -> &'static str {
        match self {
            Lang::Japanese => "評価",
            Lang::English  => "Rating",
            Lang::Chinese  => "评分",
        }
    }

    pub fn list_col_goto_real(self) -> &'static str {
        match self {
            Lang::Japanese => "実",
            Lang::English  => "Dir",
            Lang::Chinese  => "实际",
        }
    }

    pub fn list_col_goto_virtual(self) -> &'static str {
        match self {
            Lang::Japanese => "仮想",
            Lang::English  => "Virt",
            Lang::Chinese  => "虚拟",
        }
    }

    pub fn list_goto_real_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルの場所を、フォルダタブで開く",
            Lang::English  => "Open this file's location in the Folders tab",
            Lang::Chinese  => "在文件夹标签页中打开此文件所在位置",
        }
    }

    pub fn list_goto_virtual_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルの場所を登録した仮想フォルダを、仮想フォルダタブで開く",
            Lang::English  => "Open the virtual folder that registers this file's location, in the Virtual Folders tab",
            Lang::Chinese  => "在虚拟文件夹标签页中打开登记了此文件所在位置的虚拟文件夹",
        }
    }

    pub fn list_goto_virtual_many_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルの場所を登録した仮想フォルダが複数あります。押して選ぶ",
            Lang::English  => "Several virtual folders register this file's location. Click to choose one",
            Lang::Chinese  => "有多个虚拟文件夹登记了此文件所在位置。点击选择",
        }
    }

    pub fn goto_virtual_menu_title(self) -> &'static str {
        match self {
            Lang::Japanese => "開く仮想フォルダを選ぶ",
            Lang::English  => "Choose a virtual folder",
            Lang::Chinese  => "选择要打开的虚拟文件夹",
        }
    }

    pub fn list_goto_virtual_none_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルの場所を登録した仮想フォルダはありません",
            Lang::English  => "No virtual folder registers this file's location",
            Lang::Chinese  => "没有登记此文件所在位置的虚拟文件夹",
        }
    }

    pub fn list_col_place(self) -> &'static str {
        match self {
            Lang::Japanese => "場所",
            Lang::English  => "Location",
            Lang::Chinese  => "位置",
        }
    }

    pub fn list_col_visits(self) -> &'static str {
        match self {
            Lang::Japanese => "訪問回数",
            Lang::English  => "Visits",
            Lang::Chinese  => "访问次数",
        }
    }

    /// 「ページ数」列の見出し（ビューアーを開くと記録される）
    pub fn list_col_pages(self) -> &'static str {
        match self {
            Lang::Japanese => "ページ数",
            Lang::English  => "Pages",
            Lang::Chinese  => "页数",
        }
    }

    /// 「公開評価」列の見出し（アーカイブ内の info.txt にある評価。自分の「評価」とは別）
    pub fn list_col_source_rating(self) -> &'static str {
        match self {
            Lang::Japanese => "公開評価",
            Lang::English  => "Source Rating",
            Lang::Chinese  => "来源评分",
        }
    }

    /// 「公開評価」列のヒント。`kind` は "value" / "none"（確認済みで無し）/ "na"（対応外の形式）。
    pub fn list_source_rating_tip(self, kind: &str) -> &'static str {
        match (kind, self) {
            ("value", Lang::Japanese) => "公開評価（アーカイブ内の info.txt の Rating）",
            ("value", Lang::English) => "Source rating (Rating in the archive's info.txt)",
            ("value", Lang::Chinese) => "来源评分（压缩包内 info.txt 的 Rating）",
            ("none", Lang::Japanese) => "確認済み：info.txt に評価はありません",
            ("none", Lang::English) => "Checked: no rating in info.txt",
            ("none", Lang::Chinese) => "已确认：info.txt 中没有评分",
            (_, Lang::Japanese) => "この形式は info.txt の取得に対応していません",
            (_, Lang::English) => "This format does not support reading info.txt",
            (_, Lang::Chinese) => "此格式不支持读取 info.txt",
        }
    }

    /// 「詳細」列の見出し（詳細テキストのあるファイルにアイコンが付く）
    pub fn list_col_detail(self) -> &'static str {
        match self {
            Lang::Japanese => "詳細",
            Lang::English  => "Details",
            Lang::Chinese  => "详情",
        }
    }

    /// 最左の「エラー」列（無効ZIP・サムネ失敗・ネットワーク切れ）の見出し
    pub fn list_col_error(self) -> &'static str {
        match self {
            Lang::Japanese => "エラー",
            Lang::English  => "Error",
            Lang::Chinese  => "错误",
        }
    }

    /// 「エラー」列のホバー説明
    pub fn list_error_invalid_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "画像が含まれない無効なZIPです",
            Lang::English  => "Invalid archive: it contains no images",
            Lang::Chinese  => "无效的压缩包：不包含图片",
        }
    }

    pub fn list_error_thumb_tip(self, ext: &str) -> String {
        match self {
            Lang::Japanese => format!("{ext}デコード失敗"),
            Lang::English  => format!("Failed to decode {ext}"),
            Lang::Chinese  => format!("{ext}解码失败"),
        }
    }

    pub fn list_error_network_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "ネットワークの接続先に到達できません",
            Lang::English  => "The network location is unreachable",
            Lang::Chinese  => "无法访问网络位置",
        }
    }

    /// 「属性」列の保存設定マーカー（S / T / B）のホバー説明
    pub fn list_attr_sort_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "並び順を保存済み",
            Lang::English  => "Sort order saved",
            Lang::Chinese  => "已保存排序",
        }
    }

    pub fn list_attr_thumb_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "サムネイルを指定済み",
            Lang::English  => "Custom thumbnail set",
            Lang::Chinese  => "已指定缩略图",
        }
    }

    pub fn list_attr_bookmark_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "しおりあり",
            Lang::English  => "Has a bookmark",
            Lang::Chinese  => "有书签",
        }
    }

    /// ツールバーの「★/訪問回数の編集」ロックのトグル。ラベルは今の状態を明記する。
    pub fn list_edit_lock_label(self, unlocked: bool) -> &'static str {
        match (self, unlocked) {
            (Lang::Japanese, false) => "★/訪問回数の編集ロック",
            (Lang::Japanese, true)  => "★/訪問回数の編集アンロック",
            (Lang::English, false)  => "Rating/Visits edit: Locked",
            (Lang::English, true)   => "Rating/Visits edit: Unlocked",
            (Lang::Chinese, false)  => "评分/访问次数编辑：已锁定",
            (Lang::Chinese, true)   => "评分/访问次数编辑：已解锁",
        }
    }

    /// ＋－の保存に失敗したときのトースト
    pub fn list_edit_failed(self) -> &'static str {
        match self {
            Lang::Japanese => "評価・訪問回数を保存できませんでした",
            Lang::English  => "Could not save the rating or visit count",
            Lang::Chinese  => "无法保存评分或访问次数",
        }
    }

    pub fn list_edit_lock_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "押すとロックを解除して、リストの★と訪問回数を＋－で変えられます。フォルダ移動・タブ切替で自動的にロックに戻ります",
            Lang::English  => "Unlock to change ratings and visit counts with +/- in the list. Locks again when you change folder or tab",
            Lang::Chinese  => "解锁后可在列表中用 +/- 修改评分和访问次数。切换文件夹或标签页时自动重新锁定",
        }
    }

    /// 最右の「属性」列（保存設定・お気に入り）の見出し
    pub fn list_col_attr(self) -> &'static str {
        match self {
            Lang::Japanese => "属性",
            Lang::English  => "Attributes",
            Lang::Chinese  => "属性",
        }
    }

    /// リストのホバーポップアップ（サムネ）の ON/OFF チェックボックス
    pub fn view_mode_hover_popup_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ホバー時サムネ表示",
            Lang::English  => "Thumbnail on hover",
            Lang::Chinese  => "悬停时显示缩略图",
        }
    }

    #[allow(dead_code)] // 一覧ボタンはUIから外した。封印中のコードと一緒に残す
    pub fn view_mode_text_label(self) -> &'static str {
        match self {
            Lang::Japanese => "一覧",
            Lang::English  => "Text",
            Lang::Chinese  => "清单",
        }
    }

    pub fn virtual_link_broken_label(self) -> &'static str {
        match self {
            Lang::Japanese => "（リンク切れ）",
            Lang::English  => "(broken link)",
            Lang::Chinese  => "（链接失效）",
        }
    }

    pub fn virtual_register_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "仮想フォルダに正常に登録されました",
            Lang::English  => "Registered to the virtual folder",
            Lang::Chinese  => "已成功登记到虚拟文件夹",
        }
    }

    pub fn virtual_register_subs_ok(self, added: usize) -> String {
        match self {
            Lang::Japanese => format!("実サブフォルダを {added} 件登録しました"),
            Lang::English  => format!("Registered {added} real subfolder(s)"),
            Lang::Chinese  => format!("已登记 {added} 个实际子文件夹"),
        }
    }

    pub fn virtual_register_subs_none(self) -> &'static str {
        match self {
            Lang::Japanese => "登録するサブフォルダはありませんでした",
            Lang::English  => "No subfolders to register",
            Lang::Chinese  => "没有需要登记的子文件夹",
        }
    }

    pub fn virtual_subs_title(self) -> &'static str {
        match self {
            Lang::Japanese => "実サブフォルダの一括登録",
            Lang::English  => "Register Real Subfolders",
            Lang::Chinese  => "批量登记实际子文件夹",
        }
    }

    pub fn virtual_subs_body(self) -> &'static str {
        match self {
            Lang::Japanese => "実フォルダのサブフォルダのうち、未登録のものをこのフォルダの子として登録します",
            Lang::English  => "Unregistered subfolders of the real folder will be registered as children of this folder",
            Lang::Chinese  => "将把实际文件夹中尚未登记的子文件夹登记为此文件夹的子级",
        }
    }

    pub fn virtual_subs_target(self, path: &str) -> String {
        match self {
            Lang::Japanese => format!("対象: {path}"),
            Lang::English  => format!("Target: {path}"),
            Lang::Chinese  => format!("对象：{path}"),
        }
    }

    pub fn virtual_subs_real(self, path: &str) -> String {
        match self {
            Lang::Japanese => format!("実フォルダ: {path}"),
            Lang::English  => format!("Real folder: {path}"),
            Lang::Chinese  => format!("实际文件夹：{path}"),
        }
    }

    pub fn virtual_subs_deep(self) -> &'static str {
        match self {
            Lang::Japanese => "サブフォルダの子（孫以降）も登録する",
            Lang::English  => "Also register the children of the subfolders (grandchildren and below)",
            Lang::Chinese  => "同时登记子文件夹的子级（孙级及更深）",
        }
    }

    pub fn virtual_subs_note(self) -> &'static str {
        match self {
            Lang::Japanese => "登録済みのフォルダは変更されません",
            Lang::English  => "Registered folders are left unchanged",
            Lang::Chinese  => "已登记的文件夹不会被更改",
        }
    }

    pub fn virtual_register_progress(self) -> &'static str {
        match self {
            Lang::Japanese => "仮想フォルダに登録中…",
            Lang::English  => "Registering to the virtual folder…",
            Lang::Chinese  => "正在登记到虚拟文件夹…",
        }
    }

    pub fn virtual_register_failed(self, reason: &str) -> String {
        match self {
            Lang::Japanese => format!("仮想フォルダへの登録に失敗しました（{reason}）"),
            Lang::English  => format!("Failed to register to the virtual folder ({reason})"),
            Lang::Chinese  => format!("登记到虚拟文件夹失败（{reason}）"),
        }
    }

    pub fn virtual_large_title(self) -> &'static str {
        match self {
            Lang::Japanese => "サブフォルダが多数あります",
            Lang::English  => "Many Subfolders Found",
            Lang::Chinese  => "子文件夹数量众多",
        }
    }

    pub fn virtual_large_body(self, total: usize) -> String {
        match self {
            Lang::Japanese => format!("サブフォルダが {total} 件あります。どのように登録しますか？"),
            Lang::English  => format!("{total} subfolders were found. How do you want to register them?"),
            Lang::Chinese  => format!("共有 {total} 个子文件夹。要如何登记？"),
        }
    }

    pub fn virtual_large_body_capped(self, cap: usize) -> String {
        match self {
            Lang::Japanese => format!("サブフォルダが非常に多いため、{cap} 件で走査を打ち切りました。浅く登録しますか？"),
            Lang::English  => format!("There are so many subfolders that the scan stopped at {cap}. Register a shallow copy?"),
            Lang::Chinese  => format!("子文件夹过多，扫描在 {cap} 个处中止。是否仅登记浅层？"),
        }
    }

    pub fn virtual_large_over_limit(self, remaining: usize) -> String {
        match self {
            Lang::Japanese => format!("登録できる残りは {remaining} 件です"),
            Lang::English  => format!("Only {remaining} more can be registered"),
            Lang::Chinese  => format!("还可登记 {remaining} 个"),
        }
    }

    pub fn virtual_large_all(self, count: usize, capped: bool) -> String {
        let more = if capped { "+" } else { "" };
        match self {
            Lang::Japanese => format!("全部（{count}{more}件）"),
            Lang::English  => format!("All ({count}{more})"),
            Lang::Chinese  => format!("全部（{count}{more} 个）"),
        }
    }

    pub fn virtual_large_shallow(self, depth: usize, count: usize) -> String {
        match (self, depth) {
            (Lang::Japanese, 0) => format!("浅く（このフォルダのみ・{count}件）"),
            (Lang::Japanese, d) => format!("浅く（{d}階層下まで・{count}件）"),
            (Lang::English, 0)  => format!("Shallow (this folder only, {count})"),
            (Lang::English, d)  => format!("Shallow (down to {d} level(s), {count})"),
            (Lang::Chinese, 0)  => format!("浅层（仅此文件夹，{count} 个）"),
            (Lang::Chinese, d)  => format!("浅层（向下 {d} 层，{count} 个）"),
        }
    }

    pub fn virtual_reason_unreachable(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダが見つかりません、または接続できません",
            Lang::English  => "Folder not found or unreachable",
            Lang::Chinese  => "找不到文件夹或无法连接",
        }
    }

    pub fn virtual_reason_not_dir(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダではありません",
            Lang::English  => "Not a folder",
            Lang::Chinese  => "不是文件夹",
        }
    }

    pub fn virtual_reason_unreadable(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダを読み取れません",
            Lang::English  => "Cannot read the folder",
            Lang::Chinese  => "无法读取该文件夹",
        }
    }

    pub fn virtual_reason_too_large(self) -> &'static str {
        match self {
            Lang::Japanese => "サブフォルダが多すぎます",
            Lang::English  => "Too many subfolders",
            Lang::Chinese  => "子文件夹过多",
        }
    }

    pub fn virtual_reason_duplicate(self) -> &'static str {
        match self {
            Lang::Japanese => "同じ登録先に同じ実フォルダが既に登録されています",
            Lang::English  => "The same real folder is already registered at this destination",
            Lang::Chinese  => "该位置已登记同一实际文件夹",
        }
    }

    pub fn virtual_reason_limit(self, max: usize) -> String {
        match self {
            Lang::Japanese => format!("登録できる上限（{max}件）を超えます"),
            Lang::English  => format!("Exceeds the registration limit ({max})"),
            Lang::Chinese  => format!("超过可登记上限（{max} 个）"),
        }
    }

    pub fn virtual_reason_dest_missing(self) -> &'static str {
        match self {
            Lang::Japanese => "登録先の仮想フォルダが見つかりません",
            Lang::English  => "Destination virtual folder not found",
            Lang::Chinese  => "找不到目标虚拟文件夹",
        }
    }

    pub fn virtual_reason_name_invalid(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダ名が長すぎる、または空です",
            Lang::English  => "Folder name is too long or empty",
            Lang::Chinese  => "文件夹名称过长或为空",
        }
    }

    pub fn virtual_reason_db(self) -> &'static str {
        match self {
            Lang::Japanese => "データベースエラー",
            Lang::English  => "Database error",
            Lang::Chinese  => "数据库错误",
        }
    }

    pub fn virtual_overlap_same_here(self) -> &'static str {
        match self {
            Lang::Japanese => "この登録先には同じ実フォルダが既に登録されています（登録に失敗します）",
            Lang::English  => "This destination already has the same real folder (registration will fail)",
            Lang::Chinese  => "该位置已登记同一实际文件夹（登记将失败）",
        }
    }

    pub fn virtual_overlap_same(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("同じ実フォルダが別の場所に {count} 件登録済みです"),
            Lang::English  => format!("The same real folder is already registered in {count} other place(s)"),
            Lang::Chinese  => format!("同一实际文件夹已在其他 {count} 处登记"),
        }
    }

    pub fn virtual_overlap_ancestor(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("登録済みフォルダ {count} 件の配下にあたります"),
            Lang::English  => format!("It lies inside {count} registered folder(s)"),
            Lang::Chinese  => format!("位于 {count} 个已登记文件夹之内"),
        }
    }

    pub fn virtual_overlap_descendant(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("登録済みフォルダ {count} 件を含みます"),
            Lang::English  => format!("It contains {count} registered folder(s)"),
            Lang::Chinese  => format!("包含 {count} 个已登记文件夹"),
        }
    }

    pub fn virtual_delete_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "仮想フォルダを削除しました",
            Lang::English  => "Virtual folder deleted",
            Lang::Chinese  => "已删除虚拟文件夹",
        }
    }

    pub fn virtual_delete_failed(self, reason: &str) -> String {
        match self {
            Lang::Japanese => format!("仮想フォルダの削除に失敗しました（{reason}）"),
            Lang::English  => format!("Failed to delete the virtual folder ({reason})"),
            Lang::Chinese  => format!("删除虚拟文件夹失败（{reason}）"),
        }
    }

    pub fn virtual_rename_failed(self, reason: &str) -> String {
        match self {
            Lang::Japanese => format!("仮想フォルダ名の変更に失敗しました（{reason}）"),
            Lang::English  => format!("Failed to rename the virtual folder ({reason})"),
            Lang::Chinese  => format!("重命名虚拟文件夹失败（{reason}）"),
        }
    }

    pub fn virtual_rename_reason_not_found(self) -> &'static str {
        match self {
            Lang::Japanese => "対象のフォルダが見つかりません",
            Lang::English  => "The target folder was not found",
            Lang::Chinese  => "找不到目标文件夹",
        }
    }

    pub fn virtual_delete_reason_changed(self) -> &'static str {
        match self {
            Lang::Japanese => "対象のフォルダが変更されています",
            Lang::English  => "The target folder has changed",
            Lang::Chinese  => "目标文件夹已发生变化",
        }
    }

    pub fn virtual_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "OK",
            Lang::English  => "OK",
            Lang::Chinese  => "确定",
        }
    }

    pub fn search_start_button(self) -> &'static str {
        match self {
            Lang::Japanese => "検索開始",
            Lang::English  => "Search",
            Lang::Chinese  => "开始搜索",
        }
    }

    pub fn search_clear_button(self) -> &'static str {
        match self {
            Lang::Japanese => "条件クリア",
            Lang::English  => "Clear",
            Lang::Chinese  => "清除条件",
        }
    }

    pub fn search_cancel_button(self) -> &'static str {
        match self {
            Lang::Japanese => "中断",
            Lang::English  => "Stop",
            Lang::Chinese  => "中断",
        }
    }

    /// 検索結果の行ラベルに添える（中断した検索）。
    pub fn search_cancelled_suffix(self) -> &'static str {
        match self {
            Lang::Japanese => " 中断",
            Lang::English  => " stopped",
            Lang::Chinese  => " 已中断",
        }
    }

    /// 検索結果の行ラベルに添える（前回の確認で見つからず、一覧から外した件数）。
    pub fn search_unconfirmed_suffix(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!(" 確認不可{n}件"),
            Lang::English  => format!(" {n} unverified"),
            Lang::Chinese  => format!(" 无法确认{n}个"),
        }
    }

    pub fn search_base_dir_label(self) -> &'static str {
        match self {
            Lang::Japanese => "検索基底フォルダ",
            Lang::English  => "Search base folder",
            Lang::Chinese  => "搜索根目录",
        }
    }

    pub fn search_name_pattern_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名",
            Lang::English  => "Name",
            Lang::Chinese  => "文件名",
        }
    }

    pub fn search_include_subdirs_label(self) -> &'static str {
        match self {
            Lang::Japanese => "サブディレクトリを含む",
            Lang::English  => "Include subdirectories",
            Lang::Chinese  => "包含子目录",
        }
    }

    pub fn search_size_min_label(self) -> &'static str {
        match self {
            Lang::Japanese => "サイズ以上(MB)",
            Lang::English  => "Size ≥ (MB)",
            Lang::Chinese  => "大小 ≥ (MB)",
        }
    }

    pub fn search_size_max_label(self) -> &'static str {
        match self {
            Lang::Japanese => "サイズ以下(MB)",
            Lang::English  => "Size ≤ (MB)",
            Lang::Chinese  => "大小 ≤ (MB)",
        }
    }

    pub fn search_date_after_label(self) -> &'static str {
        match self {
            Lang::Japanese => "日付以降(YYYY-MM-DD)",
            Lang::English  => "After (YYYY-MM-DD)",
            Lang::Chinese  => "此日期之后 (YYYY-MM-DD)",
        }
    }

    pub fn search_date_before_label(self) -> &'static str {
        match self {
            Lang::Japanese => "日付以前(YYYY-MM-DD)",
            Lang::English  => "Before (YYYY-MM-DD)",
            Lang::Chinese  => "此日期之前 (YYYY-MM-DD)",
        }
    }

    pub fn search_mode_new(self) -> &'static str {
        match self {
            Lang::Japanese => "新",
            Lang::English  => "New",
            Lang::Chinese  => "新",
        }
    }

    pub fn search_mode_legacy(self) -> &'static str {
        match self {
            Lang::Japanese => "旧（フォルダ指定）",
            Lang::English  => "Legacy (by folder)",
            Lang::Chinese  => "旧（按文件夹）",
        }
    }

    pub fn search_new_text_label(self) -> &'static str {
        match self {
            Lang::Japanese => "検索文字列（ファイル名・タグ名）",
            Lang::English  => "Search text (file / tag names)",
            Lang::Chinese  => "搜索文字（文件名・标签名）",
        }
    }

    /// 新モードの検索文字列欄にホバーしたときの説明（ヘルプ表示のON/OFFに関わらず出す）。
    pub fn search_new_text_tooltip(self) -> &'static str {
        match self {
            Lang::Japanese => "半角、全角スペースでOR検索用の単語を増やせます。単語内にスペースがある場合は\"サン　プル\"のように\"で単語を囲ってください。フィルタ文字列も使えます",
            Lang::English  => "Separate words with half- or full-width spaces to add OR search words. If a word contains a space, enclose it in quotes, like \"Sam ple\". Filter patterns (* ? [...]) can be used too.",
            Lang::Chinese  => "可用半角或全角空格分隔，增加 OR 搜索的词。词中含空格时，请用 \" 括起来，如 \"示　例\"。也可使用过滤字符串（* ? [...]）。",
        }
    }

    pub fn search_notice_button(self) -> &'static str {
        match self {
            Lang::Japanese => "新検索モードの注意点",
            Lang::English  => "Notes on the new search mode",
            Lang::Chinese  => "新搜索模式的注意事项",
        }
    }

    pub fn search_notice_title(self) -> &'static str {
        match self {
            Lang::Japanese => "新検索モードの注意点",
            Lang::English  => "Notes on the new search mode",
            Lang::Chinese  => "新搜索模式的注意事项",
        }
    }

    pub fn search_notice_body(self) -> &'static str {
        match self {
            Lang::Japanese => "ここでの一致・類似マーカーは計算量が膨大になるのを避け、結果を素早く出すため保存済みマーカーを表示するだけで新たな検知は行わず、解決UIにも移動できません。実フォルダ・仮想フォルダの現地移動メニューがあるので現地へ移動してから解決をしてください。\n\nこのモードは、本アプリの全データベースを走査します。データベースが未構築のフォルダは、期待どおりの結果が出ないことがあります。\nデータベースは「サムネイル」と「ファイルID」の2種類に大別され、検索に使われるのはファイルIDです。サムネイルが完成しているフォルダは、おおむねファイルIDも生成済みと考えてよいです（旧バージョンのサムネイルのみのデータベースを除く）。\nまずは、漫画や画像アーカイブのあるフォルダを一通り閲覧することをおすすめします。フォルダを閲覧した時点で、そのフォルダの管理データベースが更新されます。アプリのデータベース構成が更新された後も、フォルダを閲覧し直すことで、新しい形式に更新されます。\nエクスプローラー上部のサムネイル取得数の横に、ファイルIDの取得状況（ID取得中/ID取得済）が表示されます。これを参考に、データベースを完成させてください。",
            Lang::English  => "To avoid a huge amount of computation and keep results fast, the match / similar markers here only show markers that are already saved. No new detection is performed, and you cannot jump to the resolution UI from here. Use the menu to go to the actual location in the Folders or Virtual Folders tab, and resolve them there.\n\nThis mode scans all of the app's databases. For folders whose databases have not been built yet, you may not get the results you expect.\nThe databases fall into two broad kinds, \"thumbnails\" and \"file IDs\", and search relies on the file IDs. A folder whose thumbnails are complete can generally be assumed to have its file IDs generated as well (except for databases from older versions that contain thumbnails only).\nFirst, we recommend browsing through the folders that contain manga or image archives. The folder's management database is updated at the moment you browse it. Even after the app's database structure is updated, browsing the folders again brings them up to the new format.\nThe file ID status (fetching / ready) is shown next to the thumbnail count at the top of the Explorer. Use it as a guide to complete the databases.",
            Lang::Chinese  => "为避免计算量过大并优先快速给出结果，此处的一致/相似标记只显示已保存的标记，不会进行新的检测，也无法从这里跳转到处理界面。请使用菜单跳转到文件夹或虚拟文件夹标签页中的实际位置，然后在那里处理。\n\n此模式会扫描本应用的全部数据库。尚未建立数据库的文件夹，可能无法得到预期的结果。\n数据库大致分为“缩略图”和“文件ID”两种，搜索使用的是文件ID。缩略图已完成的文件夹，通常可视为文件ID也已生成（仅包含缩略图的旧版本数据库除外）。\n建议首先浏览一遍包含漫画或图片压缩包的文件夹。浏览文件夹的同时，该文件夹的管理数据库会被更新。应用的数据库结构更新后，再次浏览文件夹，也会更新为新的格式。\n资源管理器顶部的缩略图数量旁会显示文件ID的获取状态（获取中/已获取）。请以此为参考，完成数据库的建立。",
        }
    }

    /// 検索結果（新モード）のマーカーのホバー説明の末尾に添える一文。
    pub fn cross_marker_no_jump(self) -> &'static str {
        match self {
            Lang::Japanese => "検索結果からは一致・類似ファイルリストには飛べません。",
            Lang::English  => "From search results you cannot jump to the match / similar file list.",
            Lang::Chinese  => "无法从搜索结果跳转到一致/相似文件列表。",
        }
    }

    /// 検索開始ボタンが押せないとき（条件が空）のホバー説明。
    pub fn search_condition_required(self) -> &'static str {
        match self {
            Lang::Japanese => "検索条件を1つ以上入力してください（文字列・サイズ・日付など）",
            Lang::English  => "Enter at least one search condition (text, size, date, ...)",
            Lang::Chinese  => "请至少输入一个搜索条件（文字、大小、日期等）",
        }
    }

    pub fn search_new_text_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "スペース区切りです。\"…\" で句",
            Lang::English  => "Space-separated. \"...\" for phrases",
            Lang::Chinese  => "空格分隔。\"…\" 表示短语",
        }
    }

    pub fn calendar_window_title(self) -> &'static str {
        match self {
            Lang::Japanese => "日付を選択",
            Lang::English  => "Select date",
            Lang::Chinese  => "选择日期",
        }
    }

    /// カレンダー窓の年月見出し。`month` は 1..=12（範囲外は数字表記に落とす）。
    pub fn calendar_year_month(self, year: i32, month: u8) -> String {
        match self {
            Lang::Japanese | Lang::Chinese => format!("{year}年{month}月"),
            Lang::English => {
                const NAMES: [&str; 12] = [
                    "January", "February", "March", "April", "May", "June",
                    "July", "August", "September", "October", "November", "December",
                ];
                match NAMES.get(usize::from(month).wrapping_sub(1)) {
                    Some(name) => format!("{name} {year}"),
                    None => format!("{year}-{month:02}"),
                }
            }
        }
    }

    /// 日曜始まりの曜日ヘッダ7個。
    pub fn calendar_weekdays(self) -> [&'static str; 7] {
        match self {
            Lang::Japanese => ["日", "月", "火", "水", "木", "金", "土"],
            Lang::English  => ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"],
            Lang::Chinese  => ["日", "一", "二", "三", "四", "五", "六"],
        }
    }

    pub fn calendar_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "決定",
            Lang::English  => "OK",
            Lang::Chinese  => "确定",
        }
    }

    pub fn calendar_clear(self) -> &'static str {
        match self {
            Lang::Japanese => "未指定に戻す",
            Lang::English  => "Clear",
            Lang::Chinese  => "清除",
        }
    }

    pub fn calendar_cancel(self) -> &'static str {
        match self {
            Lang::Japanese => "キャンセル",
            Lang::English  => "Cancel",
            Lang::Chinese  => "取消",
        }
    }

    /// 検索結果リストの1行ラベル（検索ファイル名/パターンが表示できるだけの文字数で見える）。
    pub fn search_result_label(self, pattern: &str, count: usize) -> String {
        let name = if pattern.trim().is_empty() {
            match self {
                Lang::Japanese => "(全ファイル)".to_string(),
                Lang::English  => "(all files)".to_string(),
                Lang::Chinese  => "(所有文件)".to_string(),
            }
        } else {
            pattern.to_string()
        };
        match self {
            Lang::Japanese => format!("{name} ({count}件)"),
            Lang::English  => format!("{name} ({count} items)"),
            Lang::Chinese  => format!("{name} ({count}项)"),
        }
    }

    /// 検索タブを開いていて、まだどの検索結果も選択していない間のアイテムペイン表示。
    pub fn search_select_result_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "検索結果を選択してください",
            Lang::English  => "Select a search result",
            Lang::Chinese  => "请选择搜索结果",
        }
    }

    pub fn search_no_results_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "検索結果はまだありません",
            Lang::English  => "No search results yet",
            Lang::Chinese  => "暂无搜索结果",
        }
    }

    pub fn favorite_unsorted_label(self) -> &'static str {
        match self {
            Lang::Japanese => "（未整理のお気に入り）",
            Lang::English  => "(Unsorted Favorites)",
            Lang::Chinese  => "（未整理的收藏）",
        }
    }

    pub fn favorite_rename_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "プロパティの変更 (F2)",
            Lang::English  => "Edit Properties (F2)",
            Lang::Chinese  => "修改属性 (F2)",
        }
    }

    pub fn favorite_delete_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入りフォルダの削除",
            Lang::English  => "Delete Favorite Folder",
            Lang::Chinese  => "删除收藏夹",
        }
    }

    pub fn favorite_dialog_title_create(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入りフォルダの新規作成",
            Lang::English  => "Create Favorite Folder",
            Lang::Chinese  => "新建收藏夹",
        }
    }

    pub fn favorite_dialog_title_rename(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入りフォルダのプロパティ",
            Lang::English  => "Favorite Folder Properties",
            Lang::Chinese  => "收藏夹属性",
        }
    }

    pub fn favorite_dialog_prompt(self) -> &'static str {
        match self {
            Lang::Japanese => "新しいお気に入りフォルダ名を設定してください",
            Lang::English  => "Enter a name for this favorite folder",
            Lang::Chinese  => "请输入收藏夹名称",
        }
    }

    pub fn favorite_dialog_marker_label(self) -> &'static str {
        match self {
            Lang::Japanese => "マーカー:",
            Lang::English  => "Marker:",
            Lang::Chinese  => "标记:",
        }
    }

    pub fn favorite_dialog_cancel(self) -> &'static str {
        match self {
            Lang::Japanese => "キャンセル",
            Lang::English  => "Cancel",
            Lang::Chinese  => "取消",
        }
    }

    pub fn favorite_dialog_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "決定",
            Lang::English  => "OK",
            Lang::Chinese  => "确定",
        }
    }

    pub fn favorite_error_name_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "名前を入力してください",
            Lang::English  => "Please enter a name",
            Lang::Chinese  => "请输入名称",
        }
    }

    pub fn favorite_error_name_too_long(self) -> &'static str {
        match self {
            Lang::Japanese => "名前が長すぎます（200文字まで）",
            Lang::English  => "Name is too long (max 200 characters)",
            Lang::Chinese  => "名称过长（最多200个字符）",
        }
    }

    pub fn favorite_error_name_conflict(self) -> &'static str {
        match self {
            Lang::Japanese => "その名前はすでに使われています",
            Lang::English  => "That name is already in use",
            Lang::Chinese  => "该名称已被使用",
        }
    }

    pub fn favorite_error_limit_reached(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入りフォルダは200個までです",
            Lang::English  => "You can create up to 200 favorite folders",
            Lang::Chinese  => "收藏夹最多可创建200个",
        }
    }

    pub fn favorite_error_generic(self) -> &'static str {
        match self {
            Lang::Japanese => "処理に失敗しました",
            Lang::English  => "Operation failed",
            Lang::Chinese  => "操作失败",
        }
    }

    // ---- カード右クリックメニューのテーマ見出し（panels.rs） ----

    pub fn menu_theme_file_settings(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル設定",
            Lang::English  => "File Settings",
            Lang::Chinese  => "文件设置",
        }
    }

    pub fn menu_theme_os_file_manager(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイラーで開く（OS）",
            Lang::English  => "Open in File Manager (OS)",
            Lang::Chinese  => "在文件管理器中打开（系统）",
        }
    }

    pub fn menu_theme_tag_learning(self) -> &'static str {
        match self {
            Lang::Japanese => "タグ学習",
            Lang::English  => "Tag Learning",
            Lang::Chinese  => "标签学习",
        }
    }

    pub fn menu_theme_favorite_manage(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入り整理",
            Lang::English  => "Manage Favorites",
            Lang::Chinese  => "整理收藏",
        }
    }

    pub fn menu_theme_virtual_folder(self) -> &'static str {
        match self {
            Lang::Japanese => "仮想フォルダ",
            Lang::English  => "Virtual Folders",
            Lang::Chinese  => "虚拟文件夹",
        }
    }

    pub fn menu_theme_view(self) -> &'static str {
        match self {
            Lang::Japanese => "表示",
            Lang::English  => "View",
            Lang::Chinese  => "显示",
        }
    }

    pub fn menu_theme_move(self) -> &'static str {
        match self {
            Lang::Japanese => "移動",
            Lang::English  => "Go To",
            Lang::Chinese  => "跳转",
        }
    }

    pub fn menu_theme_search(self) -> &'static str {
        match self {
            Lang::Japanese => "検索",
            Lang::English  => "Search",
            Lang::Chinese  => "搜索",
        }
    }

    // ---- 右クリック「タグ検索」のすだれメニュー（key_search_ui.rs） ----

    pub fn key_search_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "主要タグ検索",
            Lang::English  => "Main Tag Search",
            Lang::Chinese  => "主要标签搜索",
        }
    }

    pub fn key_search_menu_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "グループ・作者・キャラクターなど、決まった種類のタグ（とファイル名から判定した名前）で検索します。ユーザー独自のタグは対象外です。",
            Lang::English  => "Search by fixed kinds of tags (group, author, character, ...) and names detected from the file name. User-defined tags are not included.",
            Lang::Chinese  => "按固定类别的标签（团体、作者、角色等）及从文件名判断出的名称搜索。不包括用户自定义标签。",
        }
    }

    pub fn key_search_disabled_multi(self) -> &'static str {
        match self {
            Lang::Japanese => "複数選択中は使えません（1つだけ選んで右クリックしてください）",
            Lang::English  => "Not available with multiple selection (right-click a single file)",
            Lang::Chinese  => "多选时不可用（请只选一个文件后右键）",
        }
    }

    pub fn key_search_role_none(self, label: &str) -> String {
        match self {
            Lang::Japanese => format!("「{label}」は見つかりません（タグ未登録で、ファイル名からも判定できません）"),
            Lang::English  => format!("No \"{label}\" found (not tagged, and not detected from the file name)"),
            Lang::Chinese  => format!("未找到“{label}”（未登记标签，也无法从文件名判断）"),
        }
    }

    pub fn key_status_precise(self) -> &'static str {
        match self {
            Lang::Japanese => "主要タグ取得状況: メタデータから取得",
            Lang::English  => "Main tag status: from metadata",
            Lang::Chinese  => "主要标签获取状态：来自元数据",
        }
    }

    pub fn key_status_precise_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "ComicInfo.xml または meta.json から取得したタグを使っています。",
            Lang::English  => "Using tags obtained from ComicInfo.xml or meta.json.",
            Lang::Chinese  => "使用了从 ComicInfo.xml 或 meta.json 获取的标签。",
        }
    }

    pub fn key_status_simple(self) -> &'static str {
        match self {
            Lang::Japanese => "主要タグ取得状況: ファイル名から簡易取得",
            Lang::English  => "Main tag status: simple detection from file name",
            Lang::Chinese  => "主要标签获取状态：根据文件名简易获取",
        }
    }

    pub fn key_status_unavailable(self) -> &'static str {
        match self {
            Lang::Japanese => "主要タグ取得状況: 取得不可",
            Lang::English  => "Main tag status: unavailable",
            Lang::Chinese  => "主要标签获取状态：无法获取",
        }
    }

    pub fn key_status_click_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "押すと、取得状況の説明を開きます。",
            Lang::English  => "Click to open an explanation of the status.",
            Lang::Chinese  => "点击打开获取状态的说明。",
        }
    }

    pub fn key_notice_title(self) -> &'static str {
        match self {
            Lang::Japanese => "主要タグの取得状況について",
            Lang::English  => "About Main Tag Status",
            Lang::Chinese  => "关于主要标签的获取状态",
        }
    }

    /// 案内ダイアログの本文: 簡易取得のとき。
    pub fn key_notice_body_simple(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルの主要タグ（グループ・作者・キャラクターなど）は、ファイル名から簡易的に取得した名前です。\n\
メタデータ（ComicInfo.xml・meta.json）から取得したものではないため、正確でない場合があります。\n\
\n\
【括弧が無くても取得できる場合】\n\
次のどちらかの場合、ファイル名に括弧が無くても名前を取得できます。\n\
・メタデータがあり、タグの自動抽出で付与済みの場合\n\
・メインカテゴリなどを手動で正しく設定し、学習データに沿ってファイル名から抽出できる場合\n\
\n\
【正確に取得するには】\n\
フォルダを開いて、タグ管理の「現フォルダファイルのタグ自動抽出＆付与」を実行してください。\n\
フォルダを一度も開いていない場合は、メタデータの有無が未確認のため、簡易取得と表示されます。",
            Lang::English => "The main tags (group, author, character, etc.) of this file are names detected simply from the file name.\n\
They were not obtained from metadata (ComicInfo.xml / meta.json), so they may not be accurate.\n\
\n\
[Names can be detected even without brackets]\n\
In either of the following cases, a name can be detected even if the file name has no brackets.\n\
- The file has metadata and its tags were already assigned by automatic tag extraction\n\
- You set the main category etc. correctly by hand, and the name can be extracted from the file name using the learning data\n\
\n\
[To get accurate results]\n\
Open the folder and run \"Auto-extract & assign tags for files in current folder\" in Tag Manager.\n\
If you have never opened the folder, the presence of metadata is unconfirmed, so the status is shown as simple detection.",
            Lang::Chinese => "此文件的主要标签（团体、作者、角色等）是根据文件名简易获取的名称。\n\
它们并非来自元数据（ComicInfo.xml / meta.json），因此可能不准确。\n\
\n\
【没有括号也能获取的情况】\n\
在以下任一情况下，即使文件名没有括号也能获取名称。\n\
・文件有元数据，且已通过标签自动提取完成分配\n\
・手动正确设置了主类别等，并可依据学习数据从文件名中提取\n\
\n\
【要准确获取】\n\
请打开文件夹，在标签管理中执行“当前文件夹文件的标签自动提取并分配”。\n\
若从未打开过该文件夹，则元数据是否存在尚未确认，因此显示为简易获取。",
        }
    }

    /// 案内ダイアログの本文: 取得不可のとき。
    pub fn key_notice_body_unavailable(self) -> &'static str {
        match self {
            Lang::Japanese => "このファイルからは、主要タグ（グループ・作者・キャラクターなど）を取得できませんでした。\n\
\n\
【取得できない理由】\n\
・ファイルに主要タグが付いていません\n\
・ファイル名からも判定できません（括弧などの手がかりが無い、または学習データに一致しません）\n\
\n\
【取得するには】\n\
メタデータ（ComicInfo.xml・meta.json）があるファイルは、フォルダを開いて、タグ管理の「現フォルダファイルのタグ自動抽出＆付与」を実行してください。\n\
メタデータが無いファイルは、メインカテゴリなどを手動で設定し、タグ抽出用の学習を行うと、ファイル名から取得できることがあります。",
            Lang::English => "No main tags (group, author, character, etc.) could be obtained from this file.\n\
\n\
[Why they could not be obtained]\n\
- No main tags are attached to the file\n\
- They cannot be detected from the file name either (no clues such as brackets, or no match in the learning data)\n\
\n\
[To obtain them]\n\
For files with metadata (ComicInfo.xml / meta.json), open the folder and run \"Auto-extract & assign tags for files in current folder\" in Tag Manager.\n\
For files without metadata, setting the main category etc. by hand and training the tag extraction learning may allow names to be detected from the file name.",
            Lang::Chinese => "无法从此文件获取主要标签（团体、作者、角色等）。\n\
\n\
【无法获取的原因】\n\
・文件上没有主要标签\n\
・也无法从文件名判断（没有括号等线索，或与学习数据不匹配）\n\
\n\
【获取方法】\n\
对于有元数据（ComicInfo.xml / meta.json）的文件，请打开文件夹，在标签管理中执行“当前文件夹文件的标签自动提取并分配”。\n\
对于没有元数据的文件，手动设置主类别等并进行标签提取学习后，有时可从文件名中获取。",
        }
    }

    pub fn key_source_db(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイルに付いているタグから",
            Lang::English  => "from the file's tags",
            Lang::Chinese  => "来自文件的标签",
        }
    }

    pub fn key_source_file_name(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名から判定",
            Lang::English  => "detected from the file name",
            Lang::Chinese  => "根据文件名判断",
        }
    }

    pub fn key_pick_title(self, label: &str) -> String {
        match self {
            Lang::Japanese => format!("検索する「{label}」を選ぶ"),
            Lang::English  => format!("Choose {label} to Search"),
            Lang::Chinese  => format!("选择要搜索的“{label}”"),
        }
    }

    pub fn key_pick_body(self) -> &'static str {
        match self {
            Lang::Japanese => "チェックした名前のどれかに当たるファイルを探します（複数チェックはOR）。",
            Lang::English  => "Find files matching any of the checked names (multiple checks are OR).",
            Lang::Chinese  => "搜索匹配任一已勾选名称的文件（多选为“或”）。",
        }
    }

    pub fn key_pick_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "検索",
            Lang::English  => "Search",
            Lang::Chinese  => "搜索",
        }
    }

    pub fn key_search_no_ledger(self) -> &'static str {
        match self {
            Lang::Japanese => "台帳（DB）が使えないため検索できません",
            Lang::English  => "Cannot search because the ledger (DB) is unavailable",
            Lang::Chinese  => "账本（DB）不可用，无法搜索",
        }
    }

    /// タグチップの右クリックメニュー項目。`name` は右クリックした要素名（別名つきは主表記）。
    pub fn tag_chip_search_menu(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("この要素名（{name}）をタグ検索"),
            Lang::English  => format!("Tag search for this element ({name})"),
            Lang::Chinese  => format!("按此元素（{name}）标签搜索"),
        }
    }

    pub fn tag_chip_search_unset_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "未設定は検索できない",
            Lang::English  => "\"Unset\" cannot be searched",
            Lang::Chinese  => "“未设置”无法搜索",
        }
    }

    pub fn key_search_busy(self) -> &'static str {
        match self {
            Lang::Japanese => "別の検索を実行中のため、条件だけ入れました（検索は同時に1つだけです。終わってから「検索開始」を押してください）",
            Lang::English  => "Another search is running, so only the conditions were entered (one search at a time; press Start when it finishes)",
            Lang::Chinese  => "另一项搜索正在进行，仅填入了条件（同一时间只能搜索一项，结束后请点击“开始搜索”）",
        }
    }

    // ---- お気に入りタブ: 再紐付け・外す（relink_ui.rs） ----

    pub fn relink_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "移動先を指定して再紐付け",
            Lang::English  => "Specify Destination to Relink",
            Lang::Chinese  => "指定目标位置并重新关联",
        }
    }

    pub fn favorite_unset_menu(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入り設定から外す",
            Lang::English  => "Remove from Favorites",
            Lang::Chinese  => "从收藏中移除",
        }
    }

    pub fn relink_picker_title(self) -> &'static str {
        match self {
            Lang::Japanese => "移動先のフォルダを選択",
            Lang::English  => "Select Destination Folder",
            Lang::Chinese  => "选择目标文件夹",
        }
    }

    pub fn relink_picker_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "元ファイルの移動先と思われるフォルダをダブルクリックで決定します。",
            Lang::English  => "Double-click the folder where the original file was probably moved to.",
            Lang::Chinese  => "双击原文件可能被移动到的文件夹以确定。",
        }
    }

    pub fn relink_confirm_title(self) -> &'static str {
        match self {
            Lang::Japanese => "移動先を指定して検索",
            Lang::English  => "Search in Destination",
            Lang::Chinese  => "在目标位置中查找",
        }
    }

    pub fn relink_confirm_body(self, count: usize, folder: &str) -> String {
        match self {
            Lang::Japanese => format!(
                "お気に入りの{count}件について、次のフォルダの中から同じ内容のファイルを探します。\n{folder}\n\n\
                 見つかったファイルへ、お気に入りの設定を付け替えます。"
            ),
            Lang::English => format!(
                "Look for files with the same content as {count} favorite item(s) in this folder:\n{folder}\n\n\
                 Favorite settings are re-linked to the files found."
            ),
            Lang::Chinese => format!(
                "在以下文件夹中查找与{count}个收藏项内容相同的文件：\n{folder}\n\n\
                 找到后，将收藏设置转移到该文件。"
            ),
        }
    }

    pub fn relink_recursive_label(self) -> &'static str {
        match self {
            Lang::Japanese => "サブフォルダも含める（深さの制限なし）",
            Lang::English  => "Include subfolders (no depth limit)",
            Lang::Chinese  => "包含子文件夹（不限深度）",
        }
    }

    pub fn relink_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "検索する",
            Lang::English  => "Search",
            Lang::Chinese  => "查找",
        }
    }

    pub fn relink_running_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "移動先のフォルダを検索しています…",
            Lang::English  => "Searching the destination folder…",
            Lang::Chinese  => "正在目标文件夹中查找…",
        }
    }

    pub fn relink_busy_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "別の移動先検索が実行中",
            Lang::English  => "Another destination search is running",
            Lang::Chinese  => "另一个目标位置查找正在进行",
        }
    }

    /// 再紐付けの結果。件数が0の項目は出さない。全て0なら「対象がなかった」旨。
    pub fn relink_result(self, r: &crate::identity_relink::RelinkReport) -> String {
        let items: [(usize, &str, &str, &str); 6] = [
            (r.moved, "移動先へ付け替え", "Re-linked", "已转移"),
            (r.merged, "お気に入りを合流", "Merged into existing", "已合并"),
            (r.ambiguous, "候補が複数のため保留（「DB内の重複の解決」に追加）", "Ambiguous (added to duplicate resolution)", "候选不唯一而搁置（已加入重复项解决）"),
            (r.not_found, "該当ファイルなし", "Not found", "未找到"),
            (r.skipped, "対象外", "Skipped", "已跳过"),
            (r.failed, "失敗", "Failed", "失败"),
        ];
        let parts: Vec<String> = items
            .iter()
            .filter(|(n, ..)| *n > 0)
            .map(|(n, ja, en, zh)| match self {
                Lang::Japanese => format!("{ja} {n}件"),
                Lang::English => format!("{en}: {n}"),
                Lang::Chinese => format!("{zh} {n}"),
            })
            .collect();
        if parts.is_empty() {
            return match self {
                Lang::Japanese => "対象がありませんでした".to_owned(),
                Lang::English => "Nothing to process".to_owned(),
                Lang::Chinese => "没有可处理的项目".to_owned(),
            };
        }
        let sep = if self == Lang::Japanese { " / " } else { "; " };
        parts.join(sep)
    }

    pub fn favorite_unset_confirm_title(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入り設定から外す",
            Lang::English  => "Remove from Favorites",
            Lang::Chinese  => "从收藏中移除",
        }
    }

    pub fn favorite_unset_confirm_body(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("選択した{count}件を、お気に入りから外します。\n（評価・タグなど他の設定は残る）"),
            Lang::English => format!("Remove {count} selected item(s) from favorites.\n(Ratings, tags, and other settings are kept.)"),
            Lang::Chinese => format!("将选中的{count}项从收藏中移除。\n（评分、标签等其他设置将保留）"),
        }
    }

    pub fn favorite_unset_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "外す",
            Lang::English  => "Remove",
            Lang::Chinese  => "移除",
        }
    }

    pub fn favorite_unset_done_toast(self, count: usize) -> String {
        match self {
            Lang::Japanese => format!("お気に入りから{count}件を外しました"),
            Lang::English => format!("Removed {count} item(s) from favorites"),
            Lang::Chinese => format!("已从收藏中移除{count}项"),
        }
    }

    pub fn help_relink(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "移動先を指定して再紐付け",
                sections: &[
                    (
                        "",
                        "ファイルが移動・リネームされて「開けない」状態になったお気に入りを、指定したフォルダの中の\n\
                         同じ内容のファイルへ付け替えます。ファイルの内容（フィンガープリント）で照合します。",
                    ),
                    (
                        "■ 付け替えの結果",
                        "移動先に設定が何も無ければ、★・タグ・お気に入りなど全ての設定が移ります。\n\
                         移動先に既に設定があるときは、移動先の設定を正としてお気に入りだけを足し、元の記録は削除されます。\n\
                         同じ内容のファイルが複数あって決められないときは、「DB内の重複の解決」に追加されます。",
                    ),
                    (
                        "■ グレーアウトする場合",
                        "選択に、開けないお気に入り（ID記録のあるもの）が1件も含まれないときです。\n\
                         複数選択で実在するファイルが混ざるときは、開けないものだけが対象になります。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Specify Destination to Find Original",
                sections: &[
                    (
                        "",
                        "Re-links favorites whose files were moved or renamed (and can no longer be opened) to files with\n\
                         the same content inside a folder you choose. Files are matched by content (fingerprint).",
                    ),
                    (
                        "■ Result",
                        "If the destination file has no settings, all settings (rating, tags, favorites...) move to it.\n\
                         If it already has settings, its settings win; only the favorites are added and the old record is deleted.\n\
                         If several files share the same content, the case is added to \"Resolve Duplicates in DB\".",
                    ),
                    (
                        "■ When it is grayed out",
                        "When none of the selected items is an unopenable favorite with an ID record.\n\
                         With mixed selections, only the unopenable items are processed.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "指定目标位置以查找原文件",
                sections: &[
                    (
                        "",
                        "将因文件被移动或重命名而无法打开的收藏，转移到所选文件夹中内容相同的文件。\n\
                         按文件内容（指纹）进行匹配。",
                    ),
                    (
                        "■ 转移结果",
                        "目标文件没有任何设置时，评分、标签、收藏等全部设置都会转移。\n\
                         目标文件已有设置时，以目标设置为准，仅追加收藏，并删除原记录。\n\
                         存在多个内容相同的文件而无法确定时，会加入“解决DB内的重复项”。",
                    ),
                    (
                        "■ 变灰的情况",
                        "所选项中没有任何带有ID记录且无法打开的收藏时。\n\
                         混合多选时，仅处理无法打开的项目。",
                    ),
                ],
            },
        }
    }

    pub fn help_favorite_unset(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "お気に入り設定から外す",
                sections: &[(
                    "",
                    "選択したファイルをお気に入りから外します（所属フォルダも未整理も解除）。\n\
                     評価・タグなど他の設定は残ります。開けなくなったお気に入りの整理に使えます。\n\
                     2件以上を選んだときは、実行前に確認が出ます。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Remove from Favorites",
                sections: &[(
                    "",
                    "Removes the selected files from favorites (folder assignments and the unsorted state).\n\
                     Ratings, tags and other settings are kept. Useful for cleaning up favorites that can no longer be opened.\n\
                     A confirmation appears when two or more items are selected.",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "从收藏中移除",
                sections: &[(
                    "",
                    "将所选文件从收藏中移除（包括所属文件夹和未整理状态）。\n\
                     评分、标签等其他设置将保留。可用于清理无法打开的收藏。\n\
                     选择两项及以上时，执行前会弹出确认。",
                )],
            },
        }
    }

    pub fn favorite_delete_confirm_title(self) -> &'static str {
        match self {
            Lang::Japanese => "お気に入りフォルダの削除",
            Lang::English  => "Delete Favorite Folder",
            Lang::Chinese  => "删除收藏夹",
        }
    }

    pub fn favorite_delete_confirm_body(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("「{name}」を削除しますか？\n所属するファイルの登録も解除されます"),
            Lang::English  => format!("Delete \"{name}\"?\nFiles assigned to it will be unassigned."),
            Lang::Chinese  => format!("确定要删除“{name}”吗？\n所属文件的收藏关系也会被解除"),
        }
    }

    pub fn favorite_delete_confirm_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "削除する",
            Lang::English  => "Delete",
            Lang::Chinese  => "删除",
        }
    }

    pub fn toast_no_prev(self) -> &'static str {
        match self {
            Lang::Japanese => "これ以上開けるファイルは前方に存在しません",
            Lang::English  => "No more files before this one",
            Lang::Chinese  => "前方没有可打开的文件",
        }
    }

    pub fn toast_no_next(self) -> &'static str {
        match self {
            Lang::Japanese => "これ以上開けるファイルは後方に存在しません",
            Lang::English  => "No more files after this one",
            Lang::Chinese  => "后方没有可打开的文件",
        }
    }

    pub fn toast_bookmark_restored(self) -> &'static str {
        match self {
            Lang::Japanese => "前回閉じたページから復帰します",
            Lang::English  => "Resuming from where you last left off",
            Lang::Chinese  => "从上次关闭的页面继续",
        }
    }

    pub fn toast_bookmark_invalidated(self) -> &'static str {
        match self {
            Lang::Japanese => "しおりが無効になりました",
            Lang::English  => "The bookmark is no longer valid",
            Lang::Chinese  => "书签已失效",
        }
    }

    pub fn viewer_fallback(self) -> &'static str {
        match self {
            Lang::Japanese => "ビューア",
            Lang::English  => "Viewer",
            Lang::Chinese  => "查看器",
        }
    }

    pub fn thumbnail_status(
        self,
        current: usize,
        total: usize,
        errors: usize,
        replacing_old: bool,
        id_gauge: Option<IdGaugeText>,
    ) -> String {
        let mut text = match self {
            Lang::Japanese => format!("サムネイル {current}/{total}"),
            Lang::English  => format!("Thumbnails {current}/{total}"),
            Lang::Chinese  => format!("缩略图 {current}/{total}"),
        };
        if errors > 0 {
            match self {
                Lang::Japanese => text.push_str(&format!(" エラー {errors}")),
                Lang::English  => text.push_str(&format!(" Errors {errors}")),
                Lang::Chinese  => text.push_str(&format!(" 错误 {errors}")),
            }
        }
        if replacing_old {
            text.push_str(match self {
                Lang::Japanese => " 新形式に更新中",
                Lang::English  => " Updating to the new format",
                Lang::Chinese  => " 正在更新为新格式",
            });
        }
        // ファイルID取得状況は最右に書き添える。
        match id_gauge {
            None => {}
            Some(IdGaugeText::Done) => text.push_str(match self {
                Lang::Japanese => "（ID取得済）",
                Lang::English  => " (IDs ready)",
                Lang::Chinese  => "（ID已获取）",
            }),
            Some(IdGaugeText::Running { remaining }) => text.push_str(&match self {
                Lang::Japanese => format!("（ID取得中/残り{remaining}件）"),
                Lang::English  => format!(" (Fetching IDs / {remaining} left)"),
                Lang::Chinese  => format!("（ID获取中/剩余{remaining}项）"),
            }),
        }
        text
    }

    pub fn file_info(self, date_str: &str, mb: f64, filename: &str) -> String {
        match self {
            Lang::Japanese => format!("更新日時:{date_str}   ファイルサイズ：{mb:.1}MB   {filename}"),
            Lang::English  => format!("Modified:{date_str}   Size:{mb:.1}MB   {filename}"),
            Lang::Chinese  => format!("修改时间:{date_str}   大小：{mb:.1}MB   {filename}"),
        }
    }

    pub fn invalid_zip(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("「{name}」は画像が含まれない無効なZIPです。表示できません"),
            Lang::English  => format!("\"{name}\" contains no images and cannot be opened"),
            Lang::Chinese  => format!("「{name}」不包含图片，无法显示"),
        }
    }

    pub fn memory_warning_title(self) -> &'static str {
        match self {
            Lang::Japanese => "メモリ不足",
            Lang::English  => "Insufficient Memory",
            Lang::Chinese  => "内存不足",
        }
    }

    pub fn memory_warning_body(self) -> &'static str {
        match self {
            Lang::Japanese => "展開に十分なメモリが確保できません",
            Lang::English  => "Not enough memory available to open this file",
            Lang::Chinese  => "没有足够的内存来展开此文件",
        }
    }

    pub fn memory_warning_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "OK",
            Lang::English  => "OK",
            Lang::Chinese  => "确定",
        }
    }

    /// アーカイブオープン中オーバーレイ: フォーマット未確定（起動直後、最初の進捗コールバック前）の文言。
    pub fn archive_open_progress_starting(self) -> &'static str {
        match self {
            Lang::Japanese => "読み込み中…",
            Lang::English  => "Loading…",
            Lang::Chinese  => "正在读取…",
        }
    }

    /// アーカイブオープン中オーバーレイ: 件数が判明している場合の進捗文言。
    pub fn archive_open_progress(self, current: usize, total: usize) -> String {
        let percent = if total == 0 { 0 } else { (current * 100) / total };
        match self {
            Lang::Japanese => format!("読み込み中… {percent}% ({current}/{total})"),
            Lang::English  => format!("Loading… {percent}% ({current}/{total})"),
            Lang::Chinese  => format!("正在读取… {percent}% ({current}/{total})"),
        }
    }

    /// アーカイブオープン中オーバーレイ: 件数不明（tar）の場合の進捗文言。
    pub fn archive_open_progress_indeterminate(self) -> &'static str {
        match self {
            Lang::Japanese => "tarファイル読み込み中…",
            Lang::English  => "Reading tar file…",
            Lang::Chinese  => "正在读取tar文件…",
        }
    }

    /// アーカイブオープン中オーバーレイ: メモリ見積もり（サンプル画像デコード）中の文言。
    pub fn archive_open_estimating(self) -> &'static str {
        match self {
            Lang::Japanese => "確認中…",
            Lang::English  => "Checking…",
            Lang::Chinese  => "正在检查…",
        }
    }

    pub fn archive_open_cancel(self) -> &'static str {
        match self {
            Lang::Japanese => "キャンセル",
            Lang::English  => "Cancel",
            Lang::Chinese  => "取消",
        }
    }

    pub fn redecode_debounce_label(self, ms: u64) -> String {
        match self {
            Lang::Japanese => format!("[デバウンス{ms}ms]"),
            Lang::English  => format!("[Debounce {ms}ms]"),
            Lang::Chinese  => format!("[防抖{ms}ms]"),
        }
    }

    /// エクスプローラーのメニューバーのソートボタンの先頭語（続けて現在の条件を並べる）。
    pub fn sort_button_prefix(self) -> &'static str {
        match self {
            Lang::Japanese => "ソート",
            Lang::English  => "Sort",
            Lang::Chinese  => "排序",
        }
    }

    /// エクスプローラーのソートメニューの、基本キー（名前・日付・サイズ）の見出し。
    pub fn sort_menu_primary(self) -> &'static str {
        match self {
            Lang::Japanese => "基本キー",
            Lang::English  => "Primary key",
            Lang::Chinese  => "基本排序键",
        }
    }

    /// エクスプローラーのソートメニューの、評価キー（スコア・訪問回数）の見出し。
    pub fn sort_menu_rating(self) -> &'static str {
        match self {
            Lang::Japanese => "評価キー（任意）",
            Lang::English  => "Rating key (optional)",
            Lang::Chinese  => "评价排序键（可选）",
        }
    }

    /// エクスプローラーのソートメニュー下部の補足。
    pub fn sort_menu_rating_note(self) -> &'static str {
        match self {
            Lang::Japanese => "評価キーがONのときは評価キーが優先され、同順位を基本キーで並べます。任意キーの条件は選択中のボタンをもう一度押すと無効化可能です。",
            Lang::English  => "While a rating key is on it takes priority, and ties are ordered by the primary key. The optional key can be disabled by pressing its selected button again.",
            Lang::Chinese  => "开启评价排序键时优先按其排序，相同时再按基本排序键。可选键的条件可通过再次点击已选中的按钮来取消。",
        }
    }

    /// エクスプローラーのソートメニュー末尾、ビューアーのデフォルト（任意）の見出し。
    pub fn sort_menu_viewer_default(self) -> &'static str {
        match self {
            Lang::Japanese => "ビューアーのデフォルト（任意）",
            Lang::English  => "Viewer default (optional)",
            Lang::Chinese  => "查看器默认排序（可选）",
        }
    }

    /// ソートメニュー末尾の注意書き（ビューアーのデフォルトより保存済みの条件が優先される）。
    pub fn sort_menu_note(self) -> &'static str {
        match self {
            Lang::Japanese => "デフォルトキーが設定されていても、ソート条件を保存したファイルは保存された条件が優先されます。",
            Lang::English  => "Even when a default key is set, files with a saved sort condition use the saved one.",
            Lang::Chinese  => "即使设置了默认排序键，已保存排序条件的文件仍优先使用已保存的条件。",
        }
    }

    /// ビューアー上部バー右寄せの「ウィンドウ位置」メニューボタン。
    pub fn window_pos_menu_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ウィンドウ位置",
            Lang::English  => "Window Position",
            Lang::Chinese  => "窗口位置",
        }
    }

    /// ビューアー上部バー最右端の「メニューバー自動ハイド」トグルボタン。
    pub fn menubar_autohide_label(self) -> &'static str {
        match self {
            Lang::Japanese => "自動で隠す",
            Lang::English  => "Auto-hide",
            Lang::Chinese  => "自动隐藏",
        }
    }

    pub fn menubar_autohide_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "ONの間、このバーは普段は引っ込み、ウィンドウ上端にポインタを寄せると出ます",
            Lang::English  => "While ON, this bar stays hidden and appears when the pointer nears the top edge",
            Lang::Chinese  => "开启时此栏平时隐藏，指针靠近窗口顶部时显示",
        }
    }

    pub fn window_pos_apply(self) -> &'static str {
        match self {
            Lang::Japanese => "展開",
            Lang::English  => "Apply",
            Lang::Chinese  => "展开",
        }
    }

    pub fn window_pos_record(self) -> &'static str {
        match self {
            Lang::Japanese => "記録",
            Lang::English  => "Save",
            Lang::Chinese  => "记录",
        }
    }

    pub fn window_pos_delete(self) -> &'static str {
        match self {
            Lang::Japanese => "削除",
            Lang::English  => "Delete",
            Lang::Chinese  => "删除",
        }
    }

    /// スロット未保存の行に出す文言（展開はno-op）。
    pub fn window_pos_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "記録なし",
            Lang::English  => "Empty",
            Lang::Chinese  => "无记录",
        }
    }

    /// 行頭のキー名が取れない（キーボード未割り当て）ときの表示。
    pub fn window_pos_key_none(self) -> &'static str {
        "—"
    }

    /// 記録済みスロットの内容表示。モニター番号は1始まり。
    pub fn window_pos_entry(self, monitor: Option<usize>, x: i32, y: i32, w: u32, h: u32) -> String {
        let mon = match (self, monitor) {
            (Lang::Japanese, Some(n)) => format!("モニター{n}"),
            (Lang::English,  Some(n)) => format!("Monitor {n}"),
            (Lang::Chinese,  Some(n)) => format!("显示器{n}"),
            (Lang::Japanese, None)    => "モニター?".to_owned(),
            (Lang::English,  None)    => "Monitor ?".to_owned(),
            (Lang::Chinese,  None)    => "显示器?".to_owned(),
        };
        format!("{mon} ({x},{y}) {w}×{h}")
    }

    /// 「開いたとき自動展開」チェック（各行に1つ・排他）。
    pub fn window_pos_auto_apply(self) -> &'static str {
        match self {
            Lang::Japanese => "開いたとき自動展開",
            Lang::English  => "Auto-apply on open",
            Lang::Chinese  => "打开时自动展开",
        }
    }

    pub fn window_pos_auto_apply_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "ビューアーを開くたびに、このスロットの位置・サイズを適用します。チェックは1つだけです（全て外すと適用しません）。未記録のスロットは何もしません。",
            Lang::English  => "Apply this slot's position/size every time the viewer opens. Only one slot can be checked (uncheck all to disable). An empty slot does nothing.",
            Lang::Chinese  => "每次打开查看器时应用此槽位的位置与大小。只能勾选一个（全部取消则不应用）。空槽位不执行任何操作。",
        }
    }

    /// Wayland ネイティブで起動しているときの最上段の警告。
    pub fn backend_wayland_warning(self) -> &'static str {
        match self {
            Lang::Japanese => "Waylandで起動している場合はこの機能は動作しません。XWaylandで実行しなおしてください",
            Lang::English  => "This feature does not work when running on Wayland. Please restart under XWayland.",
            Lang::Chinese  => "在 Wayland 下运行时此功能无法使用。请改用 XWayland 重新运行。",
        }
    }

    pub fn backend_next_xwayland(self) -> &'static str {
        match self {
            Lang::Japanese => "次回起動時にXWaylandで起動する",
            Lang::English  => "Start with XWayland next time",
            Lang::Chinese  => "下次启动时使用 XWayland",
        }
    }

    pub fn backend_xwayland_running(self) -> &'static str {
        match self {
            Lang::Japanese => "XWaylandで起動しています。",
            Lang::English  => "Running under XWayland.",
            Lang::Chinese  => "当前正在通过 XWayland 运行。",
        }
    }

    pub fn backend_xwayland_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "もし不具合が生じていると判断した場合既定のWaylandモードで実行することをおすすめします",
            Lang::English  => "If you suspect problems, we recommend running in the default Wayland mode.",
            Lang::Chinese  => "如果您认为出现了问题，建议使用默认的 Wayland 模式运行。",
        }
    }

    pub fn backend_next_wayland(self) -> &'static str {
        match self {
            Lang::Japanese => "次回起動時にWaylandで起動する",
            Lang::English  => "Start with Wayland next time",
            Lang::Chinese  => "下次启动时使用 Wayland",
        }
    }

    /// XWayland を望まれたが DISPLAY が無く、Wayland のまま起動したとき。
    pub fn backend_xwayland_unavailable(self) -> &'static str {
        match self {
            Lang::Japanese => "XWaylandが使えない（DISPLAYが見つからない）ため、Waylandで起動しました。",
            Lang::English  => "XWayland is unavailable (DISPLAY not found), so Wayland was used.",
            Lang::Chinese  => "无法使用 XWayland（未找到 DISPLAY），已使用 Wayland 启动。",
        }
    }

    pub fn window_pos_overwrite_title(self) -> &'static str {
        match self {
            Lang::Japanese => "ウィンドウ位置の上書き",
            Lang::English  => "Overwrite window position",
            Lang::Chinese  => "覆盖窗口位置",
        }
    }

    pub fn window_pos_overwrite_body(self, key: &str) -> String {
        match self {
            Lang::Japanese => format!("{key} の記録済みの位置・サイズを、現在のビューアーの位置・サイズで上書きしますか？"),
            Lang::English  => format!("Overwrite the saved position/size of {key} with the viewer's current position/size?"),
            Lang::Chinese  => format!("用查看器当前的位置与大小覆盖 {key} 已记录的内容？"),
        }
    }

    pub fn window_pos_overwrite_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "上書き",
            Lang::English  => "Overwrite",
            Lang::Chinese  => "覆盖",
        }
    }

    /// 言語選択コンボボックス用の、その言語自身の正式名称（現在の表示言語に依存しない）。
    pub fn tag_main_edit_toggle_button(self, on: bool) -> &'static str {
        match (self, on) {
            (Lang::Japanese, true)  => "編集モードON",
            (Lang::Japanese, false) => "編集モードOFF",
            (Lang::English, true)   => "Edit Mode: ON",
            (Lang::English, false)  => "Edit Mode: OFF",
            (Lang::Chinese, true)   => "编辑模式：开",
            (Lang::Chinese, false)  => "编辑模式：关",
        }
    }

    /// メインカテゴリの表示名。保存名は使わず、表示のたびに言語別へ差し替える
    /// システムカテゴリ「アーカイブ形式」の初期名（作成後はユーザーが変更できる）
    pub fn tag_system_archive_format_name(self) -> &'static str {
        match self {
            Lang::Japanese => "アーカイブ形式",
            Lang::English  => "Archive format",
            Lang::Chinese  => "压缩包格式",
        }
    }

    /// アーカイブ形式カテゴリの、フォルダ本の要素名
    pub fn tag_format_folder_name(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダ",
            Lang::English  => "Folder",
            Lang::Chinese  => "文件夹",
        }
    }

    /// システムカテゴリの「－」が押せない理由（ヒント）
    pub fn tag_manager_system_category_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "システムのカテゴリなので削除できません（名前・色・要素は変更できます）",
            Lang::English  => "This is a system category and cannot be deleted (you can rename it, recolor it, and edit its elements)",
            Lang::Chinese  => "这是系统分类，无法删除（可以修改名称、颜色和元素）",
        }
    }

    /// カテゴリ削除の確認ダイアログ: タイトル
    pub fn tag_manager_delete_category_title(self) -> &'static str {
        match self {
            Lang::Japanese => "カテゴリの削除",
            Lang::English  => "Delete category",
            Lang::Chinese  => "删除分类",
        }
    }

    /// カテゴリ削除の確認ダイアログ: 本文（カテゴリ名・要素数）
    pub fn tag_manager_delete_category_body(self, name: &str, elements: usize) -> String {
        match self {
            Lang::Japanese => format!("カテゴリ「{name}」（要素 {elements} 個）を削除します。このカテゴリの要素は、ファイルに付いていてもタグとして使えなくなります。"),
            Lang::English  => format!("Delete the category \"{name}\" ({elements} elements)? Its elements will no longer work as tags, even on files that already have them."),
            Lang::Chinese  => format!("将删除分类“{name}”（{elements} 个元素）。该分类的元素即使已附加在文件上，也将无法作为标签使用。"),
        }
    }

    /// カテゴリ削除の確認ダイアログ: 実行ボタン
    pub fn tag_manager_delete_category_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "削除する",
            Lang::English  => "Delete",
            Lang::Chinese  => "删除",
        }
    }

    /// 「危険な設定」窓: 開くボタン
    pub fn tag_danger_button(self) -> &'static str {
        match self {
            Lang::Japanese => "危険な設定",
            Lang::English  => "Danger zone",
            Lang::Chinese  => "危险设置",
        }
    }

    pub fn tag_danger_title(self) -> &'static str {
        match self {
            Lang::Japanese => "危険な設定",
            Lang::English  => "Danger zone",
            Lang::Chinese  => "危险设置",
        }
    }

    pub fn tag_danger_trial_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "試用中は使えません。先に確定か破棄をしてください",
            Lang::English  => "Not available during a trial. Confirm or discard the trial first",
            Lang::Chinese  => "试用期间无法使用。请先确认或放弃试用",
        }
    }

    pub fn tag_danger_clear_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "タグのクリア",
            Lang::English  => "Clear tags",
            Lang::Chinese  => "清除标签",
        }
    }

    pub fn tag_danger_clear_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "タグマスター（カテゴリ・要素）を初期状態に戻し、全ファイルのタグ付けも消します。一括タグ取得でやり直したいときに使います。評価・お気に入り・学習データは消えません。",
            Lang::English  => "Resets the tag master (categories and elements) and removes the tags from every file. Use this to start over with bulk tag collection. Ratings, favorites and learning data are kept.",
            Lang::Chinese  => "将标签主表（分类和元素）恢复为初始状态，并清除所有文件的标签。用于通过批量获取标签重新开始。评分、收藏和学习数据不会被清除。",
        }
    }

    pub fn tag_danger_clear_button(self) -> &'static str {
        match self {
            Lang::Japanese => "タグを全部クリア…",
            Lang::English  => "Clear all tags…",
            Lang::Chinese  => "清除全部标签…",
        }
    }

    pub fn tag_danger_clear_unavailable(self) -> &'static str {
        match self {
            Lang::Japanese => "いまは実行できません（データベースが開けない、または一括適用の実行中です）",
            Lang::English  => "Cannot run now (the database is unavailable, or a bulk apply is running)",
            Lang::Chinese  => "目前无法执行（数据库不可用，或正在执行批量应用）",
        }
    }

    pub fn tag_danger_clear_confirm1_title(self) -> &'static str {
        match self {
            Lang::Japanese => "タグのクリア（1/2）",
            Lang::English  => "Clear tags (1/2)",
            Lang::Chinese  => "清除标签（1/2）",
        }
    }

    pub fn tag_danger_clear_confirm1_body(self) -> &'static str {
        match self {
            Lang::Japanese => "次のものを消します。\n・タグマスター（カテゴリ・要素）を初期状態に戻す\n・全ファイルのタグ付け\n\n消さないもの: 評価・お気に入り・見開きなどの設定・学習データ\n\n実行の直前に、データベースのバックアップ世代とタグマスターの世代を自動で作ります。元に戻すには、設定の「DB」タブからDBの世代を復元し、タグ管理のロールバックでマスターを戻します。",
            Lang::English  => "This will remove:\n- reset the tag master (categories and elements) to its initial state\n- the tags of every file\n\nKept: ratings, favorites, spread and other per-file settings, learning data\n\nJust before running, a database backup generation and a tag master generation are created automatically. To undo, restore the database generation from the \"DB\" settings tab and roll the tag master back from the tag manager.",
            Lang::Chinese  => "将清除以下内容：\n・将标签主表（分类和元素）恢复为初始状态\n・所有文件的标签\n\n不会清除：评分、收藏、跨页等设置、学习数据\n\n执行前会自动创建数据库备份版本和标签主表版本。如需撤销，请在设置的“数据库”标签中恢复数据库版本，并在标签管理中回滚标签主表。",
        }
    }

    pub fn tag_danger_clear_confirm2_title(self) -> &'static str {
        match self {
            Lang::Japanese => "本当にクリアしますか（2/2）",
            Lang::English  => "Really clear? (2/2)",
            Lang::Chinese  => "确定要清除吗（2/2）",
        }
    }

    pub fn tag_danger_clear_confirm2_body(self) -> &'static str {
        match self {
            Lang::Japanese => "全ファイルのタグ付けとタグマスターを消します。この操作は取り消せません（バックアップから戻すことはできます）。実行しますか？",
            Lang::English  => "This removes the tags of every file and resets the tag master. It cannot be undone (you can restore from the backups). Run it?",
            Lang::Chinese  => "将清除所有文件的标签并重置标签主表。此操作无法撤销（可从备份恢复）。确定执行吗？",
        }
    }

    pub fn tag_danger_clear_next(self) -> &'static str {
        match self {
            Lang::Japanese => "次へ",
            Lang::English  => "Next",
            Lang::Chinese  => "下一步",
        }
    }

    pub fn tag_danger_clear_run(self) -> &'static str {
        match self {
            Lang::Japanese => "クリアする",
            Lang::English  => "Clear",
            Lang::Chinese  => "清除",
        }
    }

    pub fn tag_danger_cleared_toast(self, records: usize) -> String {
        match self {
            Lang::Japanese => format!("タグをクリアしました（タグ付けの記録 {records}件を消去）"),
            Lang::English  => format!("Tags cleared ({records} tag records removed)"),
            Lang::Chinese  => format!("已清除标签（删除 {records} 条标签记录）"),
        }
    }

    pub fn tag_danger_clear_failed_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "タグのクリアに失敗しました（何も変更していません）",
            Lang::English  => "Failed to clear tags (nothing was changed)",
            Lang::Chinese  => "清除标签失败（未做任何更改）",
        }
    }

    pub fn tag_danger_recovery_none(self) -> &'static str {
        match self {
            Lang::Japanese => "リカバリポイントは未設定です",
            Lang::English  => "No recovery point is set",
            Lang::Chinese  => "尚未设置恢复点",
        }
    }

    pub fn tag_danger_recovery_status(self, when: &str, db: &str, master: &str) -> String {
        match self {
            Lang::Japanese => format!("設定済み: {when}（DB {db} ＋ マスター {master}）"),
            Lang::English  => format!("Set: {when} (DB {db} + master {master})"),
            Lang::Chinese  => format!("已设置：{when}（数据库 {db} ＋ 主表 {master}）"),
        }
    }

    pub fn tag_danger_recovery_delete_button(self) -> &'static str {
        match self {
            Lang::Japanese => "削除…",
            Lang::English  => "Delete…",
            Lang::Chinese  => "删除…",
        }
    }

    pub fn tag_danger_recovery_overwrite_title(self) -> &'static str {
        match self {
            Lang::Japanese => "リカバリポイントの上書き",
            Lang::English  => "Overwrite recovery point",
            Lang::Chinese  => "覆盖恢复点",
        }
    }

    pub fn tag_danger_recovery_overwrite_body(self) -> &'static str {
        match self {
            Lang::Japanese => "いまのタグマスターとデータベースで、設定済みのリカバリポイントを上書きします。前のリカバリポイントには戻せなくなります。",
            Lang::English  => "Overwrites the existing recovery point with the current tag master and database. You will not be able to go back to the previous recovery point.",
            Lang::Chinese  => "将用当前标签主表和数据库覆盖已设置的恢复点。之后无法再恢复到之前的恢复点。",
        }
    }

    pub fn tag_danger_recovery_overwrite_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "上書きする",
            Lang::English  => "Overwrite",
            Lang::Chinese  => "覆盖",
        }
    }

    pub fn tag_danger_recovery_delete_title(self) -> &'static str {
        match self {
            Lang::Japanese => "リカバリポイントの削除",
            Lang::English  => "Delete recovery point",
            Lang::Chinese  => "删除恢复点",
        }
    }

    pub fn tag_danger_recovery_delete_body(self) -> &'static str {
        match self {
            Lang::Japanese => "リカバリポイントを削除します。保存してあるタグマスターとデータベースのコピーが消え、復元の予約があれば取り消されます。",
            Lang::English  => "Deletes the recovery point. The saved copies of the tag master and database are removed, and any pending restore is cancelled.",
            Lang::Chinese  => "将删除恢复点。已保存的标签主表和数据库副本会被删除，已预约的恢复也会取消。",
        }
    }

    pub fn tag_danger_recovery_delete_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "削除する",
            Lang::English  => "Delete",
            Lang::Chinese  => "删除",
        }
    }

    pub fn tag_danger_recovery_set_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "リカバリポイントを設定しました",
            Lang::English  => "Recovery point set",
            Lang::Chinese  => "已设置恢复点",
        }
    }

    pub fn tag_danger_recovery_deleted_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "リカバリポイントを削除しました",
            Lang::English  => "Recovery point deleted",
            Lang::Chinese  => "已删除恢复点",
        }
    }

    /// ロールバック窓: リカバリポイントの行の見出し
    pub fn tag_gen_recovery_row(self) -> &'static str {
        match self {
            Lang::Japanese => "リカバリポイント（固定）",
            Lang::English  => "Recovery point (fixed)",
            Lang::Chinese  => "恢复点（固定）",
        }
    }

    pub fn tag_gen_recovery_row_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "主にデバッグ用です。タグマスターとデータベース全体を戻します（次回起動時に反映）",
            Lang::English  => "Mainly for debugging. Restores the tag master and the whole database (applied at the next launch)",
            Lang::Chinese  => "主要用于调试。恢复标签主表和整个数据库（下次启动时生效）",
        }
    }

    pub fn tag_gen_recovery_pending(self) -> &'static str {
        match self {
            Lang::Japanese => "リカバリポイントへの復元を予約中です（次回起動時に反映）",
            Lang::English  => "A restore to the recovery point is scheduled (applied at the next launch)",
            Lang::Chinese  => "已预约恢复到恢复点（下次启动时生效）",
        }
    }

    pub fn tag_gen_recovery_cancel(self) -> &'static str {
        match self {
            Lang::Japanese => "予約を取り消す",
            Lang::English  => "Cancel",
            Lang::Chinese  => "取消预约",
        }
    }

    pub fn tag_gen_confirm_recovery_body(self, when: &str) -> String {
        match self {
            Lang::Japanese => format!("{when} に設定したリカバリポイントへ戻します。タグマスターとデータベース全体が、アプリの再起動時にまとめて戻ります。それ以降の評価・タグ・お気に入りなどの変更は失われます。いまのデータベースは退避、いまのマスターは世代に残ります。"),
            Lang::English  => format!("Go back to the recovery point set at {when}. The tag master and the whole database are restored together when the app restarts, and changes made since then (ratings, tags, favorites, etc.) will be lost. The current database is kept as a pre-restore copy and the current master as a generation."),
            Lang::Chinese  => format!("将恢复到 {when} 设置的恢复点。标签主表和整个数据库将在应用重启时一并恢复，此后的评分、标签、收藏等更改将丢失。当前数据库会作为备份保留，当前主表会保留为版本。"),
        }
    }

    pub fn tag_gen_recovery_requested_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "リカバリポイントへの復元を予約しました。アプリの再起動で反映されます",
            Lang::English  => "Restore to the recovery point scheduled. It takes effect when the app restarts",
            Lang::Chinese  => "已预约恢复到恢复点，重启应用后生效",
        }
    }

    pub fn tag_danger_recovery_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "リカバリポイント（主にデバッグ用）",
            Lang::English  => "Recovery point (mainly for debugging)",
            Lang::Chinese  => "恢复点（主要用于调试）",
        }
    }

    pub fn tag_danger_recovery_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "いまのタグマスターとデータベース全体を、固定の1か所に保存します。ロールバックの一覧の最下段から、いつでも戻せます（ローテーションで消えません。復元は次回起動時に、マスターとDBをまとめて適用します）。",
            Lang::English  => "Saves the current tag master and the whole database in one fixed slot. You can go back from the bottom of the rollback list at any time (it is never rotated away; the restore applies the master and database together at the next launch).",
            Lang::Chinese  => "将当前标签主表和整个数据库保存到一个固定位置。可随时从回滚列表最下方恢复（不会被轮替删除；恢复将在下次启动时一并应用主表和数据库）。",
        }
    }

    pub fn tag_danger_recovery_set_button(self) -> &'static str {
        match self {
            Lang::Japanese => "現在の状態をリカバリポイントに設定…",
            Lang::English  => "Set current state as recovery point…",
            Lang::Chinese  => "将当前状态设为恢复点…",
        }
    }

    /// 世代窓: 開くボタン
    pub fn tag_gen_button(self) -> &'static str {
        match self {
            Lang::Japanese => "ロールバック",
            Lang::English  => "Rollback",
            Lang::Chinese  => "回滚",
        }
    }

    pub fn tag_gen_title(self) -> &'static str {
        match self {
            Lang::Japanese => "タグマスターのロールバック",
            Lang::English  => "Tag master rollback",
            Lang::Chinese  => "标签主表回滚",
        }
    }

    pub fn tag_gen_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "タグ管理を開いて編集するたびに、開く前の状態が履歴として自動で残ります。選んだ世代に戻せます（いまの状態も世代に残ります）。",
            Lang::English  => "Each time you open the tag manager and edit, the state before opening is kept automatically. You can roll back to a selected generation (the current state is kept too).",
            Lang::Chinese  => "每次打开标签管理并编辑时，打开前的状态会自动保留。可回滚到所选版本（当前状态也会保留）。",
        }
    }

    pub fn tag_gen_current(self) -> &'static str {
        match self {
            Lang::Japanese => "現世代（採用中）",
            Lang::English  => "Current (in use)",
            Lang::Chinese  => "当前版本（使用中）",
        }
    }

    pub fn tag_gen_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "履歴はまだありません",
            Lang::English  => "No history yet",
            Lang::Chinese  => "暂无历史",
        }
    }

    pub fn tag_gen_restore(self) -> &'static str {
        match self {
            Lang::Japanese => "ロールバックする",
            Lang::English  => "Roll back",
            Lang::Chinese  => "回滚",
        }
    }

    pub fn tag_gen_trial_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "試用中は戻せません。先に確定か破棄をしてください",
            Lang::English  => "Cannot restore during a trial. Confirm or discard the trial first",
            Lang::Chinese  => "试用期间无法恢复。请先确认或放弃试用",
        }
    }

    pub fn tag_gen_confirm_title(self) -> &'static str {
        match self {
            Lang::Japanese => "ロールバック",
            Lang::English  => "Rollback",
            Lang::Chinese  => "回滚",
        }
    }

    pub fn tag_gen_confirm_body(self, when: &str) -> String {
        match self {
            Lang::Japanese => format!("{when} の状態に戻します。いまの状態は世代に残り、DBのバックアップも1つ作ります。ファイルに付いたタグは変わりませんが、その世代に無い要素のタグは使えなくなります。"),
            Lang::English  => format!("Restore the tag master to its state at {when}. The current state is kept as a generation and a database backup is made. Tags on files are unchanged, but tags for elements missing from that generation will stop working."),
            Lang::Chinese  => format!("将标签主表恢复到 {when} 的状态。当前状态会保留为版本，并创建一份数据库备份。文件上的标签不变，但该版本中不存在的元素的标签将无法使用。"),
        }
    }

    pub fn tag_gen_restored_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "タグマスターをロールバックしました",
            Lang::English  => "Tag master rolled back",
            Lang::Chinese  => "已回滚标签主表",
        }
    }

    pub fn tag_gen_restore_failed_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "この世代を読み込めませんでした（何も変更していません）",
            Lang::English  => "Could not read this generation (nothing was changed)",
            Lang::Chinese  => "无法读取此版本（未做任何更改）",
        }
    }

    pub fn tag_main_category_name(self) -> &'static str {
        match self {
            Lang::Japanese => "メイン",
            Lang::English  => "Main",
            Lang::Chinese  => "主",
        }
    }

    /// メインカテゴリが空になったときに補填する要素の名前（補填時の言語で保存される）
    pub fn tag_main_default_element_name(self) -> &'static str {
        match self {
            Lang::Japanese => "要素補填用アイテム",
            Lang::English  => "Filler Item",
            Lang::Chinese  => "补位项",
        }
    }

    /// メインタグドラムの「未選択」仮想エントリの表示名
    pub fn tag_main_unset_label(self) -> &'static str {
        match self {
            Lang::Japanese => "（未設定）",
            Lang::English  => "(Unset)",
            Lang::Chinese  => "（未设置）",
        }
    }

    pub fn tag_main_default_element_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "メインカテゴリは要素0件を許容しないため、デフォルト要素を自動追加しました",
            Lang::English  => "The main category cannot be empty, so a default item was added automatically",
            Lang::Chinese  => "主分类不允许没有元素，已自动添加默认元素",
        }
    }


    // ── タグ学習（日本語のみ。英・中は未実装＝None/空で、日本語にフォールバックする） ──
    // 日本語の文言がまだ確定していないため、3言語化は文言確定後に行う（英・中の分岐に値を入れるだけで済む形にしてある）。

    fn learn_pick(self, ja: &'static str, en: &'static str, zh: &'static str) -> &'static str {
        let local = match self {
            Lang::Japanese => ja,
            Lang::English => en,
            Lang::Chinese => zh,
        };
        if local.is_empty() { ja } else { local }
    }

    /// タグパネル: 学習データの件数の表示
    pub fn tag_learn_status(self, n: usize) -> String {
        let ja = if n == 0 { "未学習".to_string() } else { format!("学習済 {n}件") };
        let local: Option<String> = match self {
            Lang::Japanese => None,
            Lang::English => Some(if n == 0 { "Not learned".to_string() } else { format!("Learned: {n}") }),
            Lang::Chinese => Some(if n == 0 { "未学习".to_string() } else { format!("已学习 {n}条") }),
        };
        local.unwrap_or(ja)
    }

    pub fn tag_learn_status_hover(self) -> &'static str {
        self.learn_pick("一括取得の判定を、振り分けたファイル名から学習した件数", "Number of file names you sorted that the bulk scan has learned from", "批量获取的判定所学习的、已归类文件名的数量")
    }




    /// 学習窓・ラベル窓（日本語のみ。英・中は空で日本語にフォールバック）
    pub fn tag_learn_open_button(self) -> &'static str { self.learn_pick("タグ学習…", "Tag learning…", "标签学习…") }
    pub fn tag_learn_window_title(self) -> &'static str { self.learn_pick("タグ抽出用データ学習", "Learn data for tag extraction", "标签提取用数据学习") }
    pub fn tag_learn_label_window_title(self) -> &'static str { self.learn_pick("タグ抽出用データ学習 — ラベル付け", "Learn data for tag extraction — labeling", "标签提取用数据学习 — 标注") }
    pub fn tag_learn_use_checkbox(self) -> &'static str { self.learn_pick("学習結果を使う（OFFなら従来のルールだけで判定）", "Use learned results (when off, only the conventional rules decide)", "使用学习结果（关闭时仅用原有规则判定）") }
    pub fn tag_learn_estimate_none(self) -> &'static str { self.learn_pick("目安の一致率: 学習データが10件以上になると表示します", "Estimated match rate: shown once there are 10 or more learning items", "参考匹配率：学习数据达到10条以上后显示") }
    pub fn tag_learn_estimate(self, percent: u32) -> String {
        let ja = format!("目安の一致率 約{percent}%（学習データ内の5分割検証。件数が少ないと揺れが大きくなります）");
        let local: Option<String> = match self { Lang::Japanese => None, Lang::English => Some(format!("Estimated match rate: about {percent}% (5-fold validation within the learning data; fluctuates a lot when there are few items)")), Lang::Chinese => Some(format!("参考匹配率 约{percent}%（学习数据内的5折验证。条数较少时波动较大）")) };
        local.unwrap_or(ja)
    }
    pub fn tag_learn_count_heading(self) -> &'static str { self.learn_pick("追加で学習する件数（現在のフォルダから選びます）", "Number of additional items to learn (picked from the current folder)", "追加学习的数量（从当前文件夹中选取）") }
    pub fn tag_learn_count_label(self, n: usize) -> &'static str {
        match n {
            10 => self.learn_pick("10件　手軽だが不安定", "10 items – quick but unstable", "10条　简便但不稳定"),
            20 => self.learn_pick("20件　バランス", "20 items – balanced", "20条　均衡"),
            _ => self.learn_pick("30件　手堅い（手間は中程度）", "30 items – solid (moderate effort)", "30条　稳妥（工作量适中）"),
        }
    }
    pub fn tag_learn_folder_info(self, available: usize, will_pick: usize) -> String {
        let ja = format!("このフォルダの対象: 括弧のある未学習のファイル {available}件 → {will_pick}件を選びます");
        let local: Option<String> = match self { Lang::Japanese => None, Lang::English => Some(format!("Targets in this folder: {available} unlearned files with brackets → {will_pick} will be picked")), Lang::Chinese => Some(format!("此文件夹的对象：带括号的未学习文件 {available} 个 → 将选取 {will_pick} 个")) };
        local.unwrap_or(ja)
    }
    pub fn tag_learn_start_button(self) -> &'static str { self.learn_pick("学習を始める", "Start learning", "开始学习") }
    pub fn tag_learn_start_disabled_hover(self) -> &'static str { self.learn_pick("括弧のある未学習のファイルが、現在のフォルダにありません", "There are no unlearned files with brackets in the current folder", "当前文件夹中没有带括号的未学习文件") }
    pub fn tag_learn_close_button(self) -> &'static str { self.learn_pick("閉じる", "Close", "关闭") }
    pub fn tag_learn_label_help(self) -> &'static str { self.learn_pick("ファイル名の括弧ごとに種別を確認し、違うものだけ直してください。直した行は確認済みになります。", "Check the kind of each bracket in the file name and fix only the wrong ones. Rows you fix become confirmed.", "请逐个确认文件名中括号的种类，只修改不对的。修改过的行会变为已确认。") }
    pub fn tag_learn_confirmed_count(self, confirmed: usize, total: usize) -> String {
        let ja = format!("確認済 {confirmed}/{total}");
        let local: Option<String> = match self { Lang::Japanese => None, Lang::English => Some(format!("Confirmed {confirmed}/{total}")), Lang::Chinese => Some(format!("已确认 {confirmed}/{total}")) };
        local.unwrap_or(ja)
    }
    pub fn tag_learn_confirm_all(self) -> &'static str { self.learn_pick("すべて確認済にする", "Mark all as confirmed", "全部标记为已确认") }
    pub fn tag_learn_commit_button(self) -> &'static str { self.learn_pick("学習する", "Learn", "学习") }
    pub fn tag_learn_commit_hover(self, confirmed: usize, total: usize) -> String {
        let ja = if confirmed < total { format!("確認済の{confirmed}件だけで学習します（未確認の行は学習しません）") } else { "確認済のすべてで学習します".to_string() };
        let local: Option<String> = match self { Lang::Japanese => None, Lang::English => Some(if confirmed < total { format!("Learns from only the {confirmed} confirmed rows (unconfirmed rows are not learned)") } else { "Learns from all confirmed rows".to_string() }), Lang::Chinese => Some(if confirmed < total { format!("仅使用已确认的 {confirmed} 条进行学习（未确认的行不会被学习）") } else { "使用所有已确认的行进行学习".to_string() }) };
        local.unwrap_or(ja)
    }
    pub fn tag_learn_commit_disabled_hover(self) -> &'static str { self.learn_pick("確認済の行がありません", "No confirmed rows", "没有已确认的行") }
    pub fn tag_learn_cancel_button(self) -> &'static str { self.learn_pick("キャンセル", "Cancel", "取消") }
    pub fn tag_learn_done_toast(self, n: usize) -> String {
        let ja = format!("{n}件を学習しました");
        let local: Option<String> = match self { Lang::Japanese => None, Lang::English => Some(format!("Learned {n} items")), Lang::Chinese => Some(format!("已学习 {n} 条")) };
        local.unwrap_or(ja)
    }
    pub fn tag_learn_save_failed_toast(self) -> &'static str { self.learn_pick("学習データを保存できませんでした", "Could not save the learning data", "无法保存学习数据") }


    pub fn tag_confirm_review_learned(self) -> &'static str { self.learn_pick("要確認: 学習で無視と判定", "Needs review: judged to be ignored by learning", "需确认：经学习被判定为忽略") }
    pub fn tag_confirm_role_performer(self) -> &'static str { self.learn_pick("演者", "Performer", "演员") }
    pub fn tag_confirm_role_character(self) -> &'static str { self.learn_pick("キャラ", "Character", "角色") }
    pub fn tag_confirm_role_parody(self) -> &'static str { self.learn_pick("パロディ元", "Parody", "原作") }
    pub fn tag_confirm_role_attribute(self) -> &'static str { self.learn_pick("属性", "Attribute", "属性") }
    pub fn tag_confirm_role_year_month(self) -> &'static str { self.learn_pick("年月", "Year-Month", "年月") }
    /// タグ抽出ルールの入口（仮。日本語のみ。英・中は空で日本語にフォールバック）
    /// 「タグ管理」メニューの項目（日本語のみ。英・中は空で日本語にフォールバック）
    pub fn tag_menu_learn_item(self) -> &'static str { self.learn_pick("現フォルダに対するタグ抽出用学習…", "Learn for tag extraction in the current folder…", "针对当前文件夹的标签提取学习…") }
    pub fn tag_menu_learn_use(self) -> &'static str { self.learn_pick("学習内容を使う", "Use learned content", "使用学习内容") }
    pub fn tag_menu_scan_item(self) -> &'static str { self.learn_pick("現フォルダファイルのタグ自動抽出＆付与", "Auto-extract and apply tags for files in the current folder", "自动提取并添加当前文件夹文件的标签") }
    pub fn tag_menu_edit_item(self) -> &'static str { self.learn_pick("タグ・カテゴリ編集", "Edit tags and categories", "编辑标签和分类") }
    pub fn tag_rules_open_button(self) -> &'static str { self.learn_pick("（上級者向け）タグ抽出ルール定義開始", "(Advanced) Define tag extraction rules", "（高级用户）开始定义标签提取规则") }
    pub fn tag_rules_open_hover(self) -> &'static str { self.learn_pick("タグ取得の前処理（AI generated・cosplay などのタグ抽出ルール）の一覧を開く", "Open the list of preprocessing rules for tag extraction (e.g. AI generated, cosplay)", "打开标签获取预处理（AI generated、cosplay 等标签提取规则）的列表") }
    /// メニューの項目の右に出す、ルールの件数（有効 / 全部）。
    pub fn tag_rules_count(self, enabled: usize, total: usize) -> String {
        match self {
            Lang::Japanese => if total == 0 { "ルール無し".to_string() } else { format!("有効 {enabled}件 / 全{total}件") },
            Lang::English  => if total == 0 { "No rules".to_string() } else { format!("{enabled} on / {total} total") },
            Lang::Chinese  => if total == 0 { "无规则".to_string() } else { format!("启用 {enabled} 条 / 共 {total} 条") },
        }
    }
    pub fn tag_rules_list_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "有効・無効の切り替え、削除、コピーは、押したときに保存されます。取得の確認ウィンドウをすでに開いている間は、次の取得から反映されます。",
            Lang::English  => "Toggling, deleting and copying are saved immediately. A confirmation window that is already open keeps its old rules; changes apply from the next collection.",
            Lang::Chinese  => "启用/停用、删除和复制会立即保存。已打开的确认窗口不受影响，下次获取时生效。",
        }
    }
    pub fn tag_rules_toggle(self, on: bool) -> &'static str {
        match (self, on) {
            (Lang::Japanese, true)  => "● 有効",
            (Lang::Japanese, false) => "○ 無効",
            (Lang::English, true)   => "● On",
            (Lang::English, false)  => "○ Off",
            (Lang::Chinese, true)   => "● 启用",
            (Lang::Chinese, false)  => "○ 停用",
        }
    }
    pub fn tag_rules_edit_button(self) -> &'static str {
        match self { Lang::Japanese => "編集", Lang::English => "Edit", Lang::Chinese => "编辑" }
    }

    pub fn tag_rules_delete_button(self) -> &'static str {
        match self { Lang::Japanese => "削除", Lang::English => "Delete", Lang::Chinese => "删除" }
    }
    pub fn tag_rules_delete_ask(self) -> &'static str {
        match self {
            Lang::Japanese => "このルールを削除する?",
            Lang::English  => "Delete this rule?",
            Lang::Chinese  => "删除此规则？",
        }
    }
    pub fn tag_rules_delete_do(self) -> &'static str {
        match self { Lang::Japanese => "削除する", Lang::English => "Delete", Lang::Chinese => "删除" }
    }
    pub fn tag_rules_delete_cancel(self) -> &'static str {
        match self { Lang::Japanese => "やめる", Lang::English => "Cancel", Lang::Chinese => "取消" }
    }
    pub fn tag_rules_copy_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "既に設定したルールをコピーして編集",
            Lang::English  => "Copy an existing rule to edit",
            Lang::Chinese  => "复制已有规则后编辑",
        }
    }
    pub fn tag_rules_copy_button(self) -> &'static str {
        match self { Lang::Japanese => "コピー開始", Lang::English => "Copy", Lang::Chinese => "开始复制" }
    }
    pub fn tag_rules_copy_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "選んだルールの条件と結果を引き継いだ、新しいルールを一覧に足します。",
            Lang::English  => "Adds a new rule to the list with the conditions and effects of the selected rule.",
            Lang::Chinese  => "将所选规则的条件和效果复制为一条新规则，加入列表。",
        }
    }
    pub fn tag_rules_copy_suffix(self) -> &'static str {
        match self { Lang::Japanese => " のコピー", Lang::English => " (copy)", Lang::Chinese => "（副本）" }
    }
    pub fn tag_rules_copied(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("「{name}」をコピーしました"),
            Lang::English  => format!("Copied \"{name}\""),
            Lang::Chinese  => format!("已复制“{name}”"),
        }
    }
    pub fn tag_rules_restore_button(self) -> &'static str {
        match self { Lang::Japanese => "初期ルールを足し直す", Lang::English => "Restore initial rules", Lang::Chinese => "补回初始规则" }
    }
    pub fn tag_rules_restore_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "削除した初期ルールを、「無効」で足し直します。同じ名前のルールがあれば足しません。",
            Lang::English  => "Adds back deleted initial rules as disabled. Rules with the same name are not added again.",
            Lang::Chinese  => "将已删除的初始规则以“停用”状态补回。已有同名规则时不会重复添加。",
        }
    }
    pub fn tag_rules_restore_none(self) -> &'static str {
        match self {
            Lang::Japanese => "足す初期ルールはありません",
            Lang::English  => "No initial rules to add",
            Lang::Chinese  => "没有需要补回的初始规则",
        }
    }
    pub fn tag_rules_restored(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("初期ルールを{n}件足しました（無効）"),
            Lang::English  => format!("Added {n} initial rule(s) (disabled)"),
            Lang::Chinese  => format!("已补回 {n} 条初始规则（停用）"),
        }
    }
    pub fn tag_rules_enable_needs_effect(self) -> &'static str {
        match self {
            Lang::Japanese => "このルールは効果が空のため、有効にできません（効果を選んでから有効にします）",
            Lang::English  => "This rule has no effect yet, so it cannot be enabled (choose an effect first)",
            Lang::Chinese  => "此规则尚未设置效果，无法启用（请先选择效果）",
        }
    }
    pub fn tag_rules_save_failed(self) -> &'static str {
        match self {
            Lang::Japanese => "ルールを保存できませんでした。変更は反映していません",
            Lang::English  => "Could not save the rules. The change was not applied",
            Lang::Chinese  => "无法保存规则，更改未生效",
        }
    }
    pub fn tag_rules_step_name(self, i: usize) -> &'static str {
        match (self, i) {
            (Lang::Japanese, 0) => "① 名前",
            (Lang::Japanese, 1) => "② 条件",
            (Lang::Japanese, 2) => "③ 結果",
            (Lang::Japanese, _) => "④ 確認",
            (Lang::English, 0)  => "1 Name",
            (Lang::English, 1)  => "2 Conditions",
            (Lang::English, 2)  => "3 Effects",
            (Lang::English, _)  => "4 Review",
            (Lang::Chinese, 0)  => "① 名称",
            (Lang::Chinese, 1)  => "② 条件",
            (Lang::Chinese, 2)  => "③ 效果",
            (Lang::Chinese, _)  => "④ 确认",
        }
    }
    pub fn tag_rules_step_pending_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "この画面は準備中です",
            Lang::English  => "This step is not available yet",
            Lang::Chinese  => "此步骤准备中",
        }
    }
    pub fn tag_rules_name_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "このルールの名前",
            Lang::English  => "Name of this rule",
            Lang::Chinese  => "此规则的名称",
        }
    }
    pub fn tag_rules_name_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "一覧に出る名前です。有効・無効の切り替えと削除は、一覧のカードから行います。",
            Lang::English  => "Shown in the list. Enabling, disabling and deleting are done from the cards in the list.",
            Lang::Chinese  => "显示在列表中。启用/停用和删除请在列表的卡片上进行。",
        }
    }
    pub fn tag_rules_cond_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "どんなファイルに当てはめる?",
            Lang::English  => "Which files does this rule apply to?",
            Lang::Chinese  => "适用于哪些文件？",
        }
    }
    pub fn tag_rules_cond_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "文字列は、ファイル名・info.txt の見出し行・Category・題名を、自動ですべて見ます。",
            Lang::English  => "Text is checked automatically against the file name, the info.txt title lines, Category and the title.",
            Lang::Chinese  => "文字串会自动检查文件名、info.txt 的标题行、Category 和标题。",
        }
    }
    pub fn tag_rules_text_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "文字列",
            Lang::English  => "Text",
            Lang::Chinese  => "文字串",
        }
    }
    pub fn tag_rules_how_contains(self) -> &'static str {
        match self {
            Lang::Japanese => "を含む",
            Lang::English  => "contains",
            Lang::Chinese  => "包含",
        }
    }
    pub fn tag_rules_how_prefix(self) -> &'static str {
        match self {
            Lang::Japanese => "で始まる",
            Lang::English  => "starts with",
            Lang::Chinese  => "开头为",
        }
    }
    pub fn tag_rules_how_exact(self) -> &'static str {
        match self {
            Lang::Japanese => "と一致する",
            Lang::English  => "equals",
            Lang::Chinese  => "完全一致",
        }
    }
    pub fn tag_rules_shape_prefix(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名が",
            Lang::English  => "File name has the form",
            Lang::Chinese  => "文件名的形式为",
        }
    }
    pub fn tag_rules_shape_suffix(self) -> &'static str {
        match self {
            Lang::Japanese => "の形（区切りは、前後に半角スペースのある「 - 」）",
            Lang::English  => "(separator: \" - \" with spaces on both sides)",
            Lang::Chinese  => "（分隔符为前后带空格的“ - ”）",
        }
    }
    pub fn tag_rules_add_text(self) -> &'static str {
        match self {
            Lang::Japanese => "+ 文字列の条件",
            Lang::English  => "+ Text condition",
            Lang::Chinese  => "+ 文字串条件",
        }
    }
    pub fn tag_rules_add_shape(self) -> &'static str {
        match self {
            Lang::Japanese => "+ ファイル名の形",
            Lang::English  => "+ File name form",
            Lang::Chinese  => "+ 文件名形式",
        }
    }
    pub fn tag_rules_unlimit(self) -> &'static str {
        match self {
            Lang::Japanese => "限定を解除",
            Lang::English  => "Remove limit",
            Lang::Chinese  => "解除限定",
        }
    }
    pub fn tag_rules_limited(self, targets: &str) -> String {
        match self {
            Lang::Japanese => format!("対象を限定中: {targets}"),
            Lang::English  => format!("Limited to: {targets}"),
            Lang::Chinese  => format!("已限定对象：{targets}"),
        }
    }
    pub fn tag_rules_target_file_name(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名",
            Lang::English  => "File name",
            Lang::Chinese  => "文件名",
        }
    }
    pub fn tag_rules_target_info_title(self) -> &'static str {
        match self {
            Lang::Japanese => "info.txtの見出し行",
            Lang::English  => "info.txt title lines",
            Lang::Chinese  => "info.txt 标题行",
        }
    }
    pub fn tag_rules_target_info_category(self) -> &'static str {
        match self {
            Lang::Japanese => "info.txtのCategory",
            Lang::English  => "info.txt Category",
            Lang::Chinese  => "info.txt 的 Category",
        }
    }
    pub fn tag_rules_target_title(self) -> &'static str {
        match self {
            Lang::Japanese => "題名",
            Lang::English  => "Title",
            Lang::Chinese  => "标题",
        }
    }
    pub fn tag_rules_mode_label(self) -> &'static str {
        match self {
            Lang::Japanese => "条件が複数あるとき:",
            Lang::English  => "With several conditions:",
            Lang::Chinese  => "有多个条件时：",
        }
    }
    pub fn tag_rules_mode_any(self) -> &'static str {
        match self {
            Lang::Japanese => "いずれかに当てはまる",
            Lang::English  => "Any matches",
            Lang::Chinese  => "满足任一条件",
        }
    }
    pub fn tag_rules_mode_all(self) -> &'static str {
        match self {
            Lang::Japanese => "すべてに当てはまる",
            Lang::English  => "All match",
            Lang::Chinese  => "满足所有条件",
        }
    }
    pub fn tag_rules_back_to_list(self) -> &'static str {
        match self {
            Lang::Japanese => "← 一覧へ",
            Lang::English  => "← Back to list",
            Lang::Chinese  => "← 返回列表",
        }
    }
    pub fn tag_rules_prev(self) -> &'static str {
        match self {
            Lang::Japanese => "戻る",
            Lang::English  => "Back",
            Lang::Chinese  => "上一步",
        }
    }
    pub fn tag_rules_next(self) -> &'static str {
        match self {
            Lang::Japanese => "次へ",
            Lang::English  => "Next",
            Lang::Chinese  => "下一步",
        }
    }
    pub fn tag_rules_save_and_back(self) -> &'static str {
        match self {
            Lang::Japanese => "保存して一覧へ",
            Lang::English  => "Save and back to list",
            Lang::Chinese  => "保存并返回列表",
        }
    }
    pub fn tag_rules_save_blocked_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "❗の付いたステップを直すと、保存できます",
            Lang::English  => "Fix the steps marked with ❗ to save",
            Lang::Chinese  => "修正标有 ❗ 的步骤后即可保存",
        }
    }
    pub fn tag_rules_leave_ask(self) -> &'static str {
        match self {
            Lang::Japanese => "変更が保存されていません。破棄しますか?",
            Lang::English  => "There are unsaved changes. Discard them?",
            Lang::Chinese  => "有未保存的更改。要放弃吗？",
        }
    }
    pub fn tag_rules_leave_discard(self) -> &'static str {
        match self {
            Lang::Japanese => "破棄する",
            Lang::English  => "Discard",
            Lang::Chinese  => "放弃",
        }
    }
    pub fn tag_rules_leave_stay(self) -> &'static str {
        match self {
            Lang::Japanese => "編集を続ける",
            Lang::English  => "Keep editing",
            Lang::Chinese  => "继续编辑",
        }
    }
    pub fn tag_rules_err_name_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "ルールの名前を入力してください",
            Lang::English  => "Enter a name for the rule",
            Lang::Chinese  => "请输入规则名称",
        }
    }
    pub fn tag_rules_err_name_dup(self) -> &'static str {
        match self {
            Lang::Japanese => "同じ名前のルールがあります",
            Lang::English  => "A rule with the same name already exists",
            Lang::Chinese  => "已有同名规则",
        }
    }
    pub fn tag_rules_err_no_condition(self) -> &'static str {
        match self {
            Lang::Japanese => "条件がありません。条件を1つ以上足してください",
            Lang::English  => "No conditions. Add at least one",
            Lang::Chinese  => "没有条件。请至少添加一个",
        }
    }
    pub fn tag_rules_err_text_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "文字列が空の条件があります",
            Lang::English  => "There is a condition with empty text",
            Lang::Chinese  => "有文字串为空的条件",
        }
    }
    pub fn tag_rules_new_button(self) -> &'static str {
        match self {
            Lang::Japanese => "+ 空のルール",
            Lang::English  => "+ New rule",
            Lang::Chinese  => "+ 空规则",
        }
    }
    pub fn tag_rules_new_name(self) -> &'static str {
        match self {
            Lang::Japanese => "新しいルール",
            Lang::English  => "New rule",
            Lang::Chinese  => "新规则",
        }
    }
    pub fn tag_rules_saved(self) -> &'static str {
        match self {
            Lang::Japanese => "ルールを保存しました",
            Lang::English  => "Rule saved",
            Lang::Chinese  => "已保存规则",
        }
    }
    pub fn tag_rules_describe_text(self, text: &str, how: &str) -> String {
        match self {
            Lang::Japanese => format!("「{text}」{how}"),
            Lang::English  => format!("\"{text}\" {how}"),
            Lang::Chinese  => format!("“{text}”{how}"),
        }
    }
    pub fn tag_rules_describe_shape(self, shape: &str) -> String {
        match self {
            Lang::Japanese => format!("ファイル名が {shape} の形"),
            Lang::English  => format!("File name has the form {shape}"),
            Lang::Chinese  => format!("文件名形式为 {shape}"),
        }
    }
    pub fn tag_rules_effect_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "当てはまったら、種類ごとにどうしますか？",
            Lang::English  => "When it matches, what to do for each kind?",
            Lang::Chinese  => "满足条件时，各类别如何处理？",
        }
    }
    pub fn tag_rules_effect_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "「無効」にした種類の言及は、候補から外れ、「未採用・要確認」で残ります。",
            Lang::English  => "Mentions of a kind set to \"Off\" are dropped from the candidates and kept as \"not adopted / needs review\".",
            Lang::Chinese  => "设为“停用”的类别，其提及会从候选中移除，并以“未采用、需确认”保留。",
        }
    }
    pub fn tag_rules_effect_group_existing(self) -> &'static str {
        match self {
            Lang::Japanese => "従来の種類（属性・年月は、XML/JSONがあるときに取ります）",
            Lang::English  => "Existing kinds (Attribute and Year-Month are taken when XML/JSON is present)",
            Lang::Chinese  => "现有类别（属性和年月在有 XML/JSON 时获取）",
        }
    }
    pub fn tag_rules_effect_group_new(self) -> &'static str {
        match self {
            Lang::Japanese => "新しい種類",
            Lang::English  => "New kinds",
            Lang::Chinese  => "新类别",
        }
    }
    pub fn tag_rules_effect_new_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "新しい種類は、普段は取りません。「有効」にしたルールが当てはまったファイルだけ取ります。",
            Lang::English  => "New kinds are not collected normally. They are collected only for files matched by a rule that sets them to \"On\".",
            Lang::Chinese  => "新类别平时不获取，仅在设为“启用”的规则匹配的文件上获取。",
        }
    }
    pub fn tag_rules_eff_none(self) -> &'static str {
        match self {
            Lang::Japanese => "そのまま",
            Lang::English  => "As is",
            Lang::Chinese  => "不变",
        }
    }
    pub fn tag_rules_eff_disable(self) -> &'static str {
        match self {
            Lang::Japanese => "無効",
            Lang::English  => "Off",
            Lang::Chinese  => "停用",
        }
    }
    pub fn tag_rules_eff_enable(self) -> &'static str {
        match self {
            Lang::Japanese => "有効",
            Lang::English  => "On",
            Lang::Chinese  => "启用",
        }
    }
    pub fn tag_rules_err_effect_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "効果がありません。種類を1つ以上選ぶか、一覧でこのルールを無効にしてください",
            Lang::English  => "No effect is set. Choose at least one kind, or disable this rule in the list",
            Lang::Chinese  => "未设置效果。请至少选择一个类别，或在列表中停用此规则",
        }
    }
    pub fn tag_rules_review_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "このルールの内容",
            Lang::English  => "Summary of this rule",
            Lang::Chinese  => "此规则的内容",
        }
    }
    pub fn tag_rules_trial_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "ためし判定",
            Lang::English  => "Test",
            Lang::Chinese  => "试判定",
        }
    }
    pub fn tag_rules_trial_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名などを入れると、このルールが当てはまるかを確かめられます（保存はされません）。",
            Lang::English  => "Enter a file name and so on to check whether this rule matches (nothing is saved).",
            Lang::Chinese  => "输入文件名等，可检查此规则是否匹配（不会保存）。",
        }
    }
    pub fn tag_rules_trial_file_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名（例: [Circle (Author)] Book [AI Generated].zip）",
            Lang::English  => "File name (e.g. [Circle (Author)] Book [AI Generated].zip)",
            Lang::Chinese  => "文件名（例：[Circle (Author)] Book [AI Generated].zip）",
        }
    }
    pub fn tag_rules_trial_titles_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "info.txt の見出し行（任意・複数行可）",
            Lang::English  => "info.txt title lines (optional, multiple lines allowed)",
            Lang::Chinese  => "info.txt 标题行（可选，可多行）",
        }
    }
    pub fn tag_rules_trial_category_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "info.txt の Category（任意）",
            Lang::English  => "info.txt Category (optional)",
            Lang::Chinese  => "info.txt 的 Category（可选）",
        }
    }
    pub fn tag_rules_trial_need_file(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイル名を入れると、判定します",
            Lang::English  => "Enter a file name to run the test",
            Lang::Chinese  => "输入文件名后进行判定",
        }
    }
    pub fn tag_rules_trial_hit(self) -> &'static str {
        match self {
            Lang::Japanese => "当てはまる",
            Lang::English  => "Matches",
            Lang::Chinese  => "匹配",
        }
    }
    pub fn tag_rules_trial_miss(self) -> &'static str {
        match self {
            Lang::Japanese => "当てはまらない",
            Lang::English  => "Does not match",
            Lang::Chinese  => "不匹配",
        }
    }
    pub fn tag_rules_trial_no_effect(self) -> &'static str {
        match self {
            Lang::Japanese => "効果なし（どの種類も「そのまま」）",
            Lang::English  => "No effect (every kind is \"As is\")",
            Lang::Chinese  => "无效果（所有类别均为“不变”）",
        }
    }
    pub fn tag_rules_trial_effect_disable(self, list: &str) -> String {
        match self {
            Lang::Japanese => format!("無効にする種類: {list}"),
            Lang::English  => format!("Kinds turned off: {list}"),
            Lang::Chinese  => format!("停用的类别：{list}"),
        }
    }
    pub fn tag_rules_trial_effect_enable(self, list: &str) -> String {
        match self {
            Lang::Japanese => format!("有効にする種類: {list}"),
            Lang::English  => format!("Kinds turned on: {list}"),
            Lang::Chinese  => format!("启用的类别：{list}"),
        }
    }
    pub fn tag_rules_trial_disabled_note(self) -> &'static str {
        match self {
            Lang::Japanese => "このルールは無効のため、実際の取得では成立しません（効果は、有効にしたと仮定して表示しています）",
            Lang::English  => "This rule is disabled, so it does not take effect in a real collection (effects are shown as if enabled)",
            Lang::Chinese  => "此规则已停用，实际获取时不会生效（效果按启用状态显示）",
        }
    }
    pub fn tag_rules_window_title(self) -> &'static str { self.learn_pick("タグ抽出ルール定義", "Tag extraction rules", "标签提取规则定义") }
    pub fn tag_rules_empty(self) -> &'static str { self.learn_pick("ルールはありません", "No rules", "没有规则") }
    pub fn tag_rules_disabled(self) -> &'static str { self.learn_pick("（無効）", "(disabled)", "（停用）") }
    pub fn tag_rules_summary(self, conditions: usize, match_all: bool, disable: &str, enable: &str) -> String {
        let mode = if match_all { "すべて" } else { "いずれか" };
        let dash = |s: &str| if s.is_empty() { "なし".to_string() } else { s.to_string() };
        let ja = format!("条件 {conditions}件（{mode}） / 無効: {} / 有効: {}", dash(disable), dash(enable));
        let local: Option<String> = match self { Lang::Japanese => None, Lang::English => Some({ let m = if match_all { "all" } else { "any" }; let d = |x: &str| if x.is_empty() { "none".to_string() } else { x.to_string() }; format!("Conditions: {conditions} ({m}) / Disable: {} / Enable: {}", d(disable), d(enable)) }), Lang::Chinese => Some({ let m = if match_all { "全部" } else { "任一" }; let d = |x: &str| if x.is_empty() { "无".to_string() } else { x.to_string() }; format!("条件 {conditions} 个（{m}） / 停用：{} / 启用：{}", d(disable), d(enable)) }) };
        local.unwrap_or(ja)
    }
    pub fn tag_rules_reload_button(self) -> &'static str { self.learn_pick("再読込", "Reload", "重新加载") }
    pub fn tag_rules_reload_hover(self) -> &'static str { self.learn_pick("設定フォルダのルールファイルを読み直す", "Reload the rule file from the settings folder", "重新读取设置文件夹中的规则文件") }
    pub fn tag_rules_reloaded(self, n: usize) -> String {
        let ja = format!("タグ抽出ルールを読み込みました（{n}件）");
        let local: Option<String> = match self { Lang::Japanese => None, Lang::English => Some(format!("Loaded the tag extraction rules ({n})")), Lang::Chinese => Some(format!("已加载标签提取规则（{n}条）")) };
        local.unwrap_or(ja)
    }
    pub fn tag_rules_reload_failed(self) -> &'static str { self.learn_pick("ルールファイルを読み込めませんでした（形式が壊れているか、新しい版です）", "Could not read the rule file (the format is broken or it is from a newer version)", "无法读取规则文件（格式已损坏，或是较新的版本）") }
    pub fn tag_learn_view_button(self) -> &'static str { self.learn_pick("既存の学習データを見る", "View existing learning data", "查看已有的学习数据") }
    pub fn tag_learn_clear_button(self) -> &'static str { self.learn_pick("既存の学習データを全て消去", "Delete all existing learning data", "清除所有已有的学习数据") }
    pub fn tag_learn_clear_confirm(self) -> &'static str { self.learn_pick("学習データをすべて消去します。元に戻せません。", "All learning data will be deleted. This cannot be undone.", "将清除所有学习数据，且无法恢复。") }
    pub fn tag_learn_clear_do(self) -> &'static str { self.learn_pick("消去する", "Delete", "清除") }
    pub fn tag_learn_clear_cancel(self) -> &'static str { self.learn_pick("やめる", "Cancel", "取消") }
    pub fn tag_learn_viewer_title(self) -> &'static str { self.learn_pick("学習済みデータ一覧", "Learned data list", "已学习数据列表") }
    pub fn tag_learn_viewer_empty(self) -> &'static str { self.learn_pick("学習データはありません", "No learning data", "没有学习数据") }
    pub fn tag_learn_viewer_back(self) -> &'static str { self.learn_pick("戻る", "Back", "返回") }
    pub fn tag_learn_viewer_delete(self) -> &'static str { self.learn_pick("削除", "Delete", "删除") }
    pub fn tag_learn_viewer_no_labels(self) -> &'static str { self.learn_pick("（ラベルなし＝括弧はすべて無視）", "(no labels = all brackets ignored)", "（无标注＝所有括号均被忽略）") }
    pub fn tag_learn_viewer_remove_label_hover(self) -> &'static str { self.learn_pick("このラベルだけ消す", "Remove only this label", "仅删除此标注") }
    pub fn tag_learn_intro_title(self) -> &'static str { self.learn_pick("タグ学習のご案内", "About tag learning", "标签学习说明") }
    pub fn tag_learn_intro_body(self) -> &'static str { self.learn_pick("学習データがありません。数十件のファイル名で判定を学習させると、作者・グループ・イベントなどの判定が改善します。", "There is no learning data. Teaching the judgment with a few dozen file names improves the detection of authors, groups, events and so on.", "目前没有学习数据。用几十个文件名来学习判定，可以改善对作者、团体、活动等的判定。") }
    pub fn tag_learn_intro_start(self) -> &'static str { self.learn_pick("学習する", "Learn", "学习") }
    pub fn tag_learn_intro_skip(self) -> &'static str { self.learn_pick("今回は学習せず取得", "Scan without learning this time", "本次不学习，直接获取") }
    pub fn tag_learn_intro_hide(self) -> &'static str { self.learn_pick("今後このご案内を表示しない", "Do not show this guide again", "今后不再显示此说明") }
    pub fn tag_learn_add_menu(self) -> &'static str { self.learn_pick("タグ学習に追加…", "Add to tag learning…", "添加到标签学习…") }
    pub fn tag_learn_add_menu_disabled(self) -> &'static str { self.learn_pick("括弧のないファイル名は学習できません", "File names without brackets cannot be learned", "不带括号的文件名无法学习") }
    /// ラベルの種別名（ドロップダウンの表示）
    pub fn tag_learn_label_name(self, label: crate::tag_corpus::Label) -> &'static str {
        use crate::tag_corpus::Label;
        match label {
            Label::Author => self.learn_pick("作者", "Author", "作者"),
            Label::Group => self.learn_pick("グループ", "Group", "团体"),
            Label::Event => self.learn_pick("イベント", "Event", "活动"),
            Label::Language => self.learn_pick("言語", "Language", "语言"),
            Label::Ignore => self.learn_pick("無視", "Ignore", "忽略"),
        }
    }

    pub fn tag_trial_banner(self) -> &'static str {
        match self {
            Lang::Japanese => "試用中",
            Lang::English  => "Trial",
            Lang::Chinese  => "试用中",
        }
    }

    pub fn tag_trial_banner_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "適用したタグは仮の状態です。使い心地を見て、確定か破棄を選んでください",
            Lang::English  => "The applied tags are provisional. Try them out, then confirm or discard",
            Lang::Chinese  => "已应用的标签为临时状态。试用后请选择确认或放弃",
        }
    }

    pub fn tag_trial_confirm_button(self) -> &'static str {
        match self {
            Lang::Japanese => "確定",
            Lang::English  => "Confirm",
            Lang::Chinese  => "确认",
        }
    }

    pub fn tag_trial_confirm_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "仮のタグマスターを本物にします",
            Lang::English  => "Make the provisional tag master permanent",
            Lang::Chinese  => "将临时标签主表设为正式",
        }
    }

    pub fn tag_trial_discard_button(self) -> &'static str {
        match self {
            Lang::Japanese => "破棄",
            Lang::English  => "Discard",
            Lang::Chinese  => "放弃",
        }
    }

    pub fn tag_trial_discard_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "適用で足したタグを外し、タグマスターを適用前に戻します",
            Lang::English  => "Remove the tags added by the apply and restore the tag master",
            Lang::Chinese  => "移除应用时添加的标签，并将标签主表恢复原状",
        }
    }

    pub fn tag_trial_discard_no_db(self) -> &'static str {
        match self {
            Lang::Japanese => "データベースを開けていないため、破棄できません",
            Lang::English  => "Cannot discard because the database is not open",
            Lang::Chinese  => "数据库未打开，无法放弃",
        }
    }

    pub fn tag_trial_confirm_title(self) -> &'static str {
        match self {
            Lang::Japanese => "試用の確定",
            Lang::English  => "Confirm the trial",
            Lang::Chinese  => "确认试用",
        }
    }

    pub fn tag_trial_confirm_body(self) -> &'static str {
        match self {
            Lang::Japanese => "仮のタグマスターを本物にします。確定すると、適用前の状態には戻せなくなります（適用前に作ったデータベースのバックアップ世代からは復元できます）。",
            Lang::English  => "The provisional tag master becomes permanent. After this, the pre-apply state cannot be restored here (you can still restore the database backup made before the apply).",
            Lang::Chinese  => "临时标签主表将变为正式。确认后无法在此恢复到应用前的状态（仍可使用应用前创建的数据库备份恢复）。",
        }
    }

    pub fn tag_trial_discard_title(self) -> &'static str {
        match self {
            Lang::Japanese => "試用の破棄",
            Lang::English  => "Discard the trial",
            Lang::Chinese  => "放弃试用",
        }
    }

    pub fn tag_trial_discard_body(self, files: usize, ids: usize) -> String {
        match self {
            Lang::Japanese => format!("適用で足した {ids} 件のタグ（{files} ファイル）を外し、タグマスターを適用前に戻します。試用中にタグ管理で行った編集も失われます。適用のあとに手で付けたタグには触りません。"),
            Lang::English  => format!("The {ids} tag(s) added by the apply ({files} file(s)) will be removed and the tag master restored. Edits made in the tag manager during the trial are lost too. Tags you added by hand afterwards are kept."),
            Lang::Chinese  => format!("将移除应用时添加的 {ids} 个标签（{files} 个文件），并恢复标签主表。试用期间在标签管理中的编辑也会丢失。应用之后手动添加的标签不受影响。"),
        }
    }

    pub fn tag_confirm_reattach(self) -> &'static str {
        match self {
            Lang::Japanese => "前回の自動付与分を外して付け直す",
            Lang::English  => "Remove previous auto-tags and re-apply",
            Lang::Chinese  => "移除上次自动标记后重新标记",
        }
    }

    pub fn tag_confirm_reattach_hover(self) -> &'static str {
        match self {
            Lang::Japanese => "前回「確定」した自動付与のうち、いまも付いているタグを先に外してから、今回の分を付けます。手動で付けたタグには触れません。「破棄」すると、外した分も元に戻ります。",
            Lang::English  => "Before applying, removes the tags that were auto-applied at the last confirmation and are still attached, then applies this time's tags. Tags you added manually are left alone. \"Discard\" restores the removed tags.",
            Lang::Chinese  => "先移除上次确认时自动添加且仍存在的标签，再添加本次的标签。手动添加的标签不会被改动。“放弃”时会恢复被移除的标签。",
        }
    }

    pub fn tag_trial_confirmed_record_failed(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("確定しました。ただし{n}件のファイルは、自動付与の記録を残せませんでした（ファイルが見つからない等）"),
            Lang::English  => format!("Confirmed. However, the auto-tagging record could not be saved for {n} file(s) (e.g. file not found)"),
            Lang::Chinese  => format!("已确认。但有{n}个文件未能保存自动标记记录（例如找不到文件）"),
        }
    }

    pub fn tag_trial_confirmed(self) -> &'static str {
        match self {
            Lang::Japanese => "試用を確定しました",
            Lang::English  => "Trial confirmed",
            Lang::Chinese  => "已确认试用",
        }
    }

    pub fn tag_trial_confirm_failed(self) -> &'static str {
        match self {
            Lang::Japanese => "確定に失敗しました（試用中のままです）",
            Lang::English  => "Failed to confirm (still in trial)",
            Lang::Chinese  => "确认失败（仍处于试用中）",
        }
    }

    pub fn tag_trial_discard_progress(self) -> &'static str {
        match self {
            Lang::Japanese => "試用を破棄しています…",
            Lang::English  => "Discarding the trial…",
            Lang::Chinese  => "正在放弃试用…",
        }
    }

    pub fn tag_trial_resumed(self) -> &'static str {
        match self {
            Lang::Japanese => "一括タグ付けの試用中です。タグパネルの「確定」か「破棄」を選んでください",
            Lang::English  => "A bulk-tagging trial is in progress. Choose Confirm or Discard in the tag panel",
            Lang::Chinese  => "批量打标签正在试用中。请在标签面板中选择“确认”或“放弃”",
        }
    }

    pub fn tag_trial_discarded(self, r: &crate::tag_trial::DiscardReport) -> String {
        let (ja, en, zh) = (
            if r.missing > 0 { format!("・見つからず{}件", r.missing) } else { String::new() },
            if r.missing > 0 { format!(", not found {}", r.missing) } else { String::new() },
            if r.missing > 0 { format!("、未找到 {} 个", r.missing) } else { String::new() },
        );
        let (fja, fen, fzh) = (
            if r.failed > 0 { format!("・失敗{}件", r.failed) } else { String::new() },
            if r.failed > 0 { format!(", failed {}", r.failed) } else { String::new() },
            if r.failed > 0 { format!("、失败 {} 个", r.failed) } else { String::new() },
        );
        match self {
            Lang::Japanese => format!("試用を破棄しました: タグを外したファイル{}件（変化なし{}件{}{}）", r.restored, r.unchanged, ja, fja),
            Lang::English  => format!("Trial discarded: tags removed from {} file(s) (unchanged {}{}{})", r.restored, r.unchanged, en, fen),
            Lang::Chinese  => format!("已放弃试用：已从 {} 个文件移除标签（无变化 {} 个{}{}）", r.restored, r.unchanged, zh, fzh),
        }
    }

    pub fn tag_scan_trial_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "試用中です。先に確定か破棄をしてください",
            Lang::English  => "A trial is in progress. Confirm or discard it first",
            Lang::Chinese  => "正在试用中，请先确认或放弃",
        }
    }

    pub fn tag_apply_record_failed(self) -> &'static str {
        match self {
            Lang::Japanese => "試用の記録を保存できなかったため、適用を中止しました（何も変更していません）",
            Lang::English  => "Could not save the trial record, so the apply was aborted (nothing was changed)",
            Lang::Chinese  => "无法保存试用记录，已中止应用（未做任何更改）",
        }
    }

    pub fn tag_scan_unavailable_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダ（仮想フォルダを含む）を表示していて、アーカイブがあるときだけ使えます",
            Lang::English  => "Available only while viewing a folder (virtual folders included) that contains archives",
            Lang::Chinese  => "仅在查看包含压缩包的文件夹（含虚拟文件夹）时可用",
        }
    }

    /// 走査中の進捗表示
    pub fn tag_scan_progress(self, done: usize, total: usize) -> String {
        match self {
            Lang::Japanese => format!("タグ情報を取得中… {done} / {total}"),
            Lang::English  => format!("Collecting tag info… {done} / {total}"),
            Lang::Chinese  => format!("正在获取标签信息… {done} / {total}"),
        }
    }

    /// 走査完了のトースト（info.txt あり／なし／対象外の内訳）
    pub fn tag_scan_done(self, total: usize, found: usize, absent: usize, other: usize) -> String {
        match self {
            Lang::Japanese => format!("{total}件を走査: info.txt あり {found}件 / なし {absent}件 / zip以外 {other}件"),
            Lang::English  => format!("Scanned {total}: info.txt found {found} / none {absent} / non-zip {other}"),
            Lang::Chinese  => format!("已扫描 {total} 个：有 info.txt {found} 个 / 无 {absent} 个 / 非 zip {other} 个"),
        }
    }

    /// 候補生成の結果（件数は 形式・メイン・言語・イベント・作者・グループ の順）と、窓ごとの新規要素数・警告
    pub fn tag_candidates_summary(self, counts: [usize; 6], new_elements: (usize, usize)) -> String {
        let [f, m, l, e, a, g] = counts;
        let (w1, w2) = new_elements;
        match self {
            Lang::Japanese => format!("候補: 形式{f}・カテゴリ{m}・言語{l}・イベント{e}・作者{a}・グループ{g} / 新規要素 窓1:{w1}個 窓2:{w2}個"),
            Lang::English  => format!("Candidates: format {f}, category {m}, language {l}, event {e}, author {a}, group {g} / new elements: window1 {w1}, window2 {w2}"),
            Lang::Chinese  => format!("候选：格式{f}、类别{m}、语言{l}、活动{e}、作者{a}、团体{g} / 新元素：窗口1 {w1}、窗口2 {w2}"),
        }
    }

    pub fn tag_confirm_title_one(self) -> &'static str {
        match self {
            Lang::Japanese => "タグ候補の確認 (1/2): 形式・カテゴリ・言語・イベント",
            Lang::English  => "Confirm tag candidates (1/2): format, category, language, event",
            Lang::Chinese  => "确认标签候选 (1/2)：格式、类别、语言、活动",
        }
    }

    pub fn tag_confirm_title_two(self) -> &'static str {
        match self {
            Lang::Japanese => "タグ候補の確認 (2/2): 作者・グループ",
            Lang::English  => "Confirm tag candidates (2/2): authors and groups",
            Lang::Chinese  => "确认标签候选 (2/2)：作者、团体",
        }
    }

    pub fn tag_confirm_opt_width(self) -> &'static str {
        match self {
            Lang::Japanese => "全角半角",
            Lang::English  => "Full/half width",
            Lang::Chinese  => "全角半角",
        }
    }

    pub fn tag_confirm_opt_space(self) -> &'static str {
        match self {
            Lang::Japanese => "スペース無視",
            Lang::English  => "Ignore spaces",
            Lang::Chinese  => "忽略空格",
        }
    }

    pub fn tag_confirm_opt_hyphen(self) -> &'static str {
        match self {
            Lang::Japanese => "ハイフン・アンダーバー無視",
            Lang::English  => "Ignore hyphens/underscores",
            Lang::Chinese  => "忽略连字符/下划线",
        }
    }

    pub fn tag_confirm_opt_symbols(self) -> &'static str {
        match self {
            Lang::Japanese => "特殊文字を除く",
            Lang::English  => "Remove special characters",
            Lang::Chinese  => "去除特殊字符",
        }
    }

    pub fn tag_confirm_opt_romaji(self) -> &'static str {
        match self {
            Lang::Japanese => "ローマ字の表記ゆれ",
            Lang::English  => "Romaji spelling variants",
            Lang::Chinese  => "罗马字拼写差异",
        }
    }

    pub fn tag_confirm_threshold(self) -> &'static str {
        match self {
            Lang::Japanese => "類似度のしきい値",
            Lang::English  => "Similarity threshold",
            Lang::Chinese  => "相似度阈值",
        }
    }








    pub fn tag_confirm_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "表示する候補がありません",
            Lang::English  => "No candidates to show",
            Lang::Chinese  => "没有可显示的候选",
        }
    }


    pub fn tag_confirm_back(self) -> &'static str {
        match self {
            Lang::Japanese => "戻る",
            Lang::English  => "Back",
            Lang::Chinese  => "返回",
        }
    }


    pub fn tag_confirm_apply_pending(self) -> &'static str {
        match self {
            Lang::Japanese => "いまは適用できません（DBが使えないか、適用中です）",
            Lang::English  => "Cannot apply now (the database is unavailable or an apply is in progress)",
            Lang::Chinese  => "目前无法应用（数据库不可用或正在应用）",
        }
    }

    pub fn tag_confirm_no_candidates(self) -> &'static str {
        match self {
            Lang::Japanese => "付けられるタグ候補がありませんでした",
            Lang::English  => "No tag candidates were found",
            Lang::Chinese  => "没有可添加的标签候选",
        }
    }

    pub fn tag_confirm_role_format(self) -> &'static str {
        match self {
            Lang::Japanese => "アーカイブ形式",
            Lang::English  => "Archive format",
            Lang::Chinese  => "压缩包格式",
        }
    }

    pub fn tag_confirm_role_main(self) -> &'static str {
        match self {
            Lang::Japanese => "カテゴリ（メインタグ）",
            Lang::English  => "Category (main tag)",
            Lang::Chinese  => "类别（主标签）",
        }
    }

    pub fn tag_confirm_role_language(self) -> &'static str {
        match self {
            Lang::Japanese => "言語",
            Lang::English  => "Language",
            Lang::Chinese  => "语言",
        }
    }

    pub fn tag_confirm_role_event(self) -> &'static str {
        match self {
            Lang::Japanese => "イベント",
            Lang::English  => "Event",
            Lang::Chinese  => "活动",
        }
    }

    pub fn tag_confirm_role_author(self) -> &'static str {
        match self {
            Lang::Japanese => "作者",
            Lang::English  => "Authors",
            Lang::Chinese  => "作者",
        }
    }

    pub fn tag_confirm_role_group(self) -> &'static str {
        match self {
            Lang::Japanese => "グループ",
            Lang::English  => "Groups",
            Lang::Chinese  => "团体",
        }
    }



    /// 「DB」タブ: 一括タグ取得の、カテゴリごとの新規要素数の上限
    pub fn settings_tag_new_limit_label(self) -> &'static str {
        match self {
            Lang::Japanese => "一括タグ取得: 1カテゴリあたりの新規要素の上限",
            Lang::English  => "Bulk tag collection: new-element limit per category",
            Lang::Chinese  => "批量获取标签：每个分类的新元素上限",
        }
    }

    pub fn settings_tag_new_limit_value(self, n: u32) -> String {
        match self {
            Lang::Japanese => format!("{n} 個"),
            Lang::English  => format!("{n}"),
            Lang::Chinese  => format!("{n} 个"),
        }
    }

    pub fn settings_tag_new_limit_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "作者・グループなど、カテゴリごとに数えます。上限を超えると、確認ウィンドウで「5000個拡張する」か「上限を維持して切り捨てる」かを選べます。",
            Lang::English  => "Counted per category (author, group, etc.). When exceeded, the confirmation window lets you either expand the limit by 5000 or keep it and cut the excess.",
            Lang::Chinese  => "按分类（作者、团体等）分别计数。超过上限时，可在确认窗口中选择“扩展5000个”或“保持上限并舍弃超出部分”。",
        }
    }

    /// 設定窓（DB）: 新規に登録する要素の主表記の言語
    pub fn settings_tag_register_name_label(self) -> &'static str {
        match self {
            Lang::Japanese => "新規要素の登録表記",
            Lang::English  => "Name form for new elements",
            Lang::Chinese  => "新建元素的登记写法",
        }
    }

    pub fn settings_tag_register_name_follow(self) -> &'static str {
        match self {
            Lang::Japanese => "表示言語に合わせる",
            Lang::English  => "Follow display language",
            Lang::Chinese  => "跟随显示语言",
        }
    }

    pub fn settings_tag_register_name_japanese(self) -> &'static str {
        match self {
            Lang::Japanese => "日本語優先",
            Lang::English  => "Japanese first",
            Lang::Chinese  => "日语优先",
        }
    }

    pub fn settings_tag_register_name_english(self) -> &'static str {
        match self {
            Lang::Japanese => "英語優先",
            Lang::English  => "English first",
            Lang::Chinese  => "英语优先",
        }
    }

    pub fn settings_tag_register_name_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "一括タグ取得で新しく作る要素の主表記（A|B の先頭）を選びます。英日の表記が両方あるときだけ効き、もう一方は別名になります。すでに登録した要素は書き換えません。表示言語に合わせると、日本語表示なら日本語、それ以外は英字だけの表記になります。",
            Lang::English  => "Chooses the main form (the first of A|B) of elements newly created by the bulk tag collection. It only matters when both an English and a Japanese form exist; the other becomes an alias. Existing elements are never rewritten. \"Follow display language\" uses Japanese for the Japanese UI and the Latin-only form otherwise.",
            Lang::Chinese  => "选择批量获取标签时新建元素的主写法（A|B 的第一项）。仅在同时存在英文和日文写法时生效，另一种写法作为别名。已登记的元素不会被改写。“跟随显示语言”在日语界面下使用日文写法，其他界面使用纯英文写法。",
        }
    }



    /// 上限超過ダイアログ: 1カテゴリぶんの行
    pub fn tag_limit_row(self, category: &str, new_count: usize, over: usize) -> String {
        match self {
            Lang::Japanese => format!("・{category}: 新規 {new_count}個（{over}個超過）"),
            Lang::English  => format!("- {category}: {new_count} new ({over} over)"),
            Lang::Chinese  => format!("- {category}：新增 {new_count} 个（超出 {over} 个）"),
        }
    }

    pub fn tag_limit_expand(self, step: usize) -> String {
        match self {
            Lang::Japanese => format!("{step}個拡張する"),
            Lang::English  => format!("Expand by {step}"),
            Lang::Chinese  => format!("扩展{step}个"),
        }
    }

    pub fn tag_limit_keep(self) -> &'static str {
        match self {
            Lang::Japanese => "上限を維持する",
            Lang::English  => "Keep the limit",
            Lang::Chinese  => "保持上限",
        }
    }

    /// 確認ウィンドウ: 上限のため除いた件数の表示。`rows` は「作者 123個」などを並べたもの。
    pub fn tag_confirm_truncated(self, rows: &str) -> String {
        match self {
            Lang::Japanese => format!("⚠ 上限のため、新規登録しない要素があります（{rows}）。その要素が付くはずだったファイルにはタグが付きません"),
            Lang::English  => format!("⚠ Some elements are not registered because of the limit ({rows}). Files that would have received them get no tag"),
            Lang::Chinese  => format!("⚠ 因上限，部分元素不会新建（{rows}）。本应附带这些元素的文件将不会获得标签"),
        }
    }

    pub fn tag_confirm_limit_pending(self) -> &'static str {
        match self {
            Lang::Japanese => "新規要素が上限を超えています。拡張するか、上限を維持するかを選んでください",
            Lang::English  => "New elements exceed the limit. Choose to expand it or keep it",
            Lang::Chinese  => "新元素超过上限。请选择扩展或保持上限",
        }
    }







    pub fn tag_confirm_filter_label(self) -> &'static str {
        match self {
            Lang::Japanese => "名前で絞り込み",
            Lang::English  => "Filter by name",
            Lang::Chinese  => "按名称筛选",
        }
    }

    pub fn tag_confirm_filter_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "別名を含む部分一致",
            Lang::English  => "Partial match (incl. aliases)",
            Lang::Chinese  => "部分匹配（含别名）",
        }
    }








    pub fn tag_confirm_primary_alias(self) -> &'static str {
        match self {
            Lang::Japanese => "先頭見出しにする別名",
            Lang::English  => "Alias shown first",
            Lang::Chinese  => "作为首要显示的别名",
        }
    }


    pub fn tag_confirm_merge_err_too_few(self) -> &'static str {
        match self {
            Lang::Japanese => "まとめるには2件以上チェックしてください",
            Lang::English  => "Check at least 2 rows to merge",
            Lang::Chinese  => "请至少勾选 2 项",
        }
    }

    pub fn tag_confirm_merge_err_mixed(self) -> &'static str {
        match self {
            Lang::Japanese => "種類が違う行はまとめられません",
            Lang::English  => "Rows of different kinds cannot be merged",
            Lang::Chinese  => "不同种类的行无法合并",
        }
    }

    pub fn tag_confirm_merge_err_multiple(self, a: &str, b: &str) -> String {
        match self {
            Lang::Japanese => format!("異なる既存要素「{a}」「{b}」に一致するため、まとめられません（既存要素どうしの統合は非対応）"),
            Lang::English  => format!("Cannot merge: matches different existing elements \"{a}\" and \"{b}\" (merging existing elements is not supported)"),
            Lang::Chinese  => format!("无法合并：匹配了不同的现有元素“{a}”“{b}”（不支持合并现有元素）"),
        }
    }

    pub fn tag_confirm_merge_err_overlap(self, alias: &str, element: &str) -> String {
        match self {
            Lang::Japanese => format!("別名「{alias}」が既存要素「{element}」の別名と重なるため、まとめられません"),
            Lang::English  => format!("Cannot merge: alias \"{alias}\" overlaps the existing element \"{element}\""),
            Lang::Chinese  => format!("无法合并：别名“{alias}”与现有元素“{element}”重叠"),
        }
    }

    pub fn tag_rename_review_title(self) -> &'static str {
        match self {
            Lang::Japanese => "既存要素の名前の書き換え",
            Lang::English  => "Renaming existing elements",
            Lang::Chinese  => "重命名现有元素",
        }
    }

    pub fn tag_rename_review_intro(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("次の既存要素{n}個に別名を追加して、名前を書き換えます（適用前にDBのバックアップを取ります）。"),
            Lang::English  => format!("{n} existing element(s) will be renamed by adding aliases (the DB is backed up first)."),
            Lang::Chinese  => format!("将为 {n} 个现有元素添加别名并重命名（应用前会备份数据库）。"),
        }
    }

    pub fn tag_rename_review_conflicts(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("別名が他の要素と重なるため、名前を書き換えない候補が{n}件あります（タグだけ付きます）。"),
            Lang::English  => format!("{n} candidate(s) will not be renamed because the alias overlaps another element (tags are still applied)."),
            Lang::Chinese  => format!("有 {n} 项因别名与其他元素重叠而不会重命名（仍会添加标签）。"),
        }
    }

    pub fn tag_rename_review_apply(self) -> &'static str {
        match self {
            Lang::Japanese => "このまま適用",
            Lang::English  => "Apply",
            Lang::Chinese  => "应用",
        }
    }

    pub fn tag_confirm_apply_none(self) -> &'static str {
        match self {
            Lang::Japanese => "付けるタグがありません（採用された候補がありません）",
            Lang::English  => "Nothing to apply (no adopted candidates)",
            Lang::Chinese  => "没有可应用的标签（没有已采用的候选）",
        }
    }

    pub fn tag_apply_progress(self) -> &'static str {
        match self {
            Lang::Japanese => "バックアップを作成して、タグを付けています…",
            Lang::English  => "Backing up and applying tags…",
            Lang::Chinese  => "正在备份并添加标签…",
        }
    }

    pub fn tag_apply_backup_failed(self) -> &'static str {
        match self {
            Lang::Japanese => "バックアップに失敗したため、何も変更せずに中止しました",
            Lang::English  => "Backup failed; aborted without changing anything",
            Lang::Chinese  => "备份失败，已中止，未做任何更改",
        }
    }

    pub fn tag_apply_done(self, r: &crate::tag_apply::ApplyReport) -> String {
        let fail_ja = if r.failed > 0 { format!("・失敗{}件", r.failed) } else { String::new() };
        let fail_en = if r.failed > 0 { format!(", failed {}", r.failed) } else { String::new() };
        let fail_zh = if r.failed > 0 { format!("、失败 {} 个", r.failed) } else { String::new() };
        // 別名まわり（あるときだけ付ける）。
        let (rn_ja, rn_en, rn_zh) = if r.renamed_elements > 0 {
            (
                format!("・別名を追加した既存要素{}個", r.renamed_elements),
                format!(", existing elements given aliases {}", r.renamed_elements),
                format!("、添加别名的现有元素 {} 个", r.renamed_elements),
            )
        } else {
            (String::new(), String::new(), String::new())
        };
        let (cf_ja, cf_en, cf_zh) = if r.alias_conflicts > 0 {
            (
                format!(" / 別名が重なり追加しなかった{}件", r.alias_conflicts),
                format!(" / aliases skipped due to overlap: {}", r.alias_conflicts),
                format!(" / 因别名重叠未添加：{} 项", r.alias_conflicts),
            )
        } else {
            (String::new(), String::new(), String::new())
        };
        // 前回の自動付与分を外して付け直したとき（あるときだけ付ける）。
        let (dt_ja, dt_en, dt_zh) = if r.detached_files > 0 {
            (
                format!(" / 前回の自動付与分を外したファイル{}件", r.detached_files),
                format!(" / files whose previous auto-tags were removed: {}", r.detached_files),
                format!(" / 已移除上次自动标记的文件：{} 个", r.detached_files),
            )
        } else {
            (String::new(), String::new(), String::new())
        };
        match self {
            Lang::Japanese => format!(
                "タグを付けました: {}件（変化なし{}件{}） / 新規要素{}個・新規カテゴリ{}個{}{}{} / バックアップ: {}",
                r.tagged, r.unchanged, fail_ja, r.new_elements, r.new_categories, rn_ja, cf_ja, dt_ja, r.backup
            ),
            Lang::English => format!(
                "Tags applied: {} file(s) (unchanged {}{}) / new elements {}, new categories {}{}{}{} / backup: {}",
                r.tagged, r.unchanged, fail_en, r.new_elements, r.new_categories, rn_en, cf_en, dt_en, r.backup
            ),
            Lang::Chinese => format!(
                "已添加标签：{} 个文件（无变化 {} 个{}） / 新元素 {} 个、新类别 {} 个{}{}{} / 备份：{}",
                r.tagged, r.unchanged, fail_zh, r.new_elements, r.new_categories, rn_zh, cf_zh, dt_zh, r.backup
            ),
        }
    }

    /// 新規要素が上限を超えたときのエラー（何もせず終了する）
    pub fn tag_scan_cancelled(self, done: usize, total: usize) -> String {
        match self {
            Lang::Japanese => format!("タグ情報の取得をキャンセルしました（{done} / {total}件まで）"),
            Lang::English  => format!("Tag info collection cancelled ({done} / {total})"),
            Lang::Chinese  => format!("已取消获取标签信息（{done} / {total}）"),
        }
    }

    pub fn tag_panel_manager_button(self) -> &'static str {
        match self {
            Lang::Japanese => "🏷 タグ管理",
            Lang::English  => "🏷 Tag Manager",
            Lang::Chinese  => "🏷 标签管理",
        }
    }

    pub fn tag_panel_hq_preview_toggle(self) -> &'static str {
        match self {
            Lang::Japanese => "🖼 高画質プレビュー",
            Lang::English  => "🖼 HQ Preview",
            Lang::Chinese  => "🖼 高画质预览",
        }
    }

    pub fn tag_panel_no_target(self) -> &'static str {
        match self {
            Lang::Japanese => "タグ表示対象なし",
            Lang::English  => "No item to show tags for",
            Lang::Chinese  => "无可显示标签的对象",
        }
    }

    pub fn tag_panel_no_selected_tags(self) -> &'static str {
        match self {
            Lang::Japanese => "（選択済みタグなし）",
            Lang::English  => "(No tags selected)",
            Lang::Chinese  => "（未选择标签）",
        }
    }

    pub fn tag_manager_title(self) -> &'static str {
        match self {
            Lang::Japanese => "タグ管理",
            Lang::English  => "Tag Manager",
            Lang::Chinese  => "标签管理",
        }
    }

    pub fn tag_manager_select_category_prompt(self) -> &'static str {
        match self {
            Lang::Japanese => "カテゴリを選択してください",
            Lang::English  => "Select a category",
            Lang::Chinese  => "请选择分类",
        }
    }

    pub fn tag_manager_category_list(self) -> &'static str {
        match self {
            Lang::Japanese => "カテゴリリスト",
            Lang::English  => "Categories",
            Lang::Chinese  => "分类列表",
        }
    }

    /// 新規カテゴリ作成時の初期名（保存される）
    pub fn tag_manager_new_category_name(self, n: usize) -> String {
        match self {
            Lang::Japanese => format!("新規カテゴリ{n}"),
            Lang::English  => format!("New Category {n}"),
            Lang::Chinese  => format!("新分类{n}"),
        }
    }

    pub fn tag_manager_category_label_main(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("{name}（メイン）"),
            Lang::English  => format!("{name} (Main)"),
            Lang::Chinese  => format!("{name}（主）"),
        }
    }

    /// 要素を持つtierが無く、ピッカーから呼び出せないカテゴリの表示
    pub fn tag_manager_category_label_incomplete(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("{name}（未成立）"),
            Lang::English  => format!("{name} (Incomplete)"),
            Lang::Chinese  => format!("{name}（未完成）"),
        }
    }

    pub fn tag_manager_selected_category_label(self) -> &'static str {
        match self {
            Lang::Japanese => "選択中カテゴリ:",
            Lang::English  => "Selected category:",
            Lang::Chinese  => "当前分类：",
        }
    }

    pub fn tag_manager_edit_button(self) -> &'static str {
        match self {
            Lang::Japanese => "編集",
            Lang::English  => "Edit",
            Lang::Chinese  => "编辑",
        }
    }

    pub fn tag_manager_multi_select(self) -> &'static str {
        match self {
            Lang::Japanese => "複数選択",
            Lang::English  => "Multi-select",
            Lang::Chinese  => "多选",
        }
    }

    pub fn tag_manager_single_select(self) -> &'static str {
        match self {
            Lang::Japanese => "単一選択",
            Lang::English  => "Single-select",
            Lang::Chinese  => "单选",
        }
    }

    pub fn tag_manager_category_color_label(self) -> &'static str {
        match self {
            Lang::Japanese => "カテゴリ色:",
            Lang::English  => "Category color:",
            Lang::Chinese  => "分类颜色：",
        }
    }

    pub fn tag_manager_random_color(self) -> &'static str {
        match self {
            Lang::Japanese => "ランダム",
            Lang::English  => "Random",
            Lang::Chinese  => "随机",
        }
    }

    pub fn tag_manager_add_tier_at_top(self) -> &'static str {
        match self {
            Lang::Japanese => "＋（先頭に追加）",
            Lang::English  => "＋ (Add at top)",
            Lang::Chinese  => "＋（添加到开头）",
        }
    }

    pub fn tag_manager_delete_tier(self) -> &'static str {
        match self {
            Lang::Japanese => "tier削除",
            Lang::English  => "Delete tier",
            Lang::Chinese  => "删除等级",
        }
    }

    pub fn tag_manager_empty_element(self) -> &'static str {
        match self {
            Lang::Japanese => "(空)",
            Lang::English  => "(empty)",
            Lang::Chinese  => "(空)",
        }
    }

    pub fn tag_manager_bulk_add_label(self) -> &'static str {
        match self {
            Lang::Japanese => "一括追加:",
            Lang::English  => "Bulk add:",
            Lang::Chinese  => "批量添加：",
        }
    }

    pub fn tag_manager_bulk_add_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "要素A, 要素B, 要素C（カンマ内に , を含めたい場合は ,, ）",
            Lang::English  => "Item A, Item B, Item C (use ,, for a literal comma)",
            Lang::Chinese  => "元素A, 元素B, 元素C（名称中需包含逗号时请用 ,,）",
        }
    }

    pub fn tag_manager_no_elements_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "（要素なし。上の欄から追加）",
            Lang::English  => "(No items. Add from the field above)",
            Lang::Chinese  => "（无元素。请从上方输入框添加）",
        }
    }

    /// メニューバーの「ビューアー復帰」ボタン（画面外へ行ったビューアー窓を中央へ戻す）。
    pub fn viewer_recover_button(self) -> &'static str {
        match self {
            Lang::Japanese => "[ビューアー復帰]",
            Lang::English  => "[Recover Viewer]",
            Lang::Chinese  => "[找回查看器]",
        }
    }

    pub fn help_viewer_recover(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "ビューアー復帰",
                sections: &[(
                    "[ビューアー復帰]",
                    "画面外に出てしまったビューアーを、いまいるモニターの中央へ戻します。\n\
                     ビューアーが開いているときだけ押せます。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Recover Viewer",
                sections: &[(
                    "[Recover Viewer]",
                    "Brings a viewer window that has gone off-screen back to the center of its monitor.\n\
                     Available only while the viewer is open.",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "找回查看器",
                sections: &[(
                    "[找回查看器]",
                    "将跑到屏幕之外的查看器窗口移回所在显示器的中央。\n\
                     仅在查看器打开时可用。",
                )],
            },
        }
    }

    pub fn settings_button(self) -> &'static str {
        match self {
            Lang::Japanese => "[設定]",
            Lang::English  => "[Settings]",
            Lang::Chinese  => "[设置]",
        }
    }

    pub fn settings_title(self) -> &'static str {
        match self {
            Lang::Japanese => "設定",
            Lang::English  => "Settings",
            Lang::Chinese  => "设置",
        }
    }

    pub fn settings_close(self) -> &'static str {
        match self {
            Lang::Japanese => "閉じる",
            Lang::English  => "Close",
            Lang::Chinese  => "关闭",
        }
    }

    pub fn settings_apply(self) -> &'static str {
        match self {
            Lang::Japanese => "反映",
            Lang::English  => "Apply",
            Lang::Chinese  => "应用",
        }
    }

    pub fn settings_tab_common(self) -> &'static str {
        match self {
            Lang::Japanese => "共通",
            Lang::English  => "Common",
            Lang::Chinese  => "通用",
        }
    }

    pub fn settings_tab_anim(self) -> &'static str {
        match self {
            Lang::Japanese => "アニメ設定",
            Lang::English  => "Animation",
            Lang::Chinese  => "动画设置",
        }
    }

    pub fn settings_tab_static(self) -> &'static str {
        match self {
            Lang::Japanese => "静止画設定",
            Lang::English  => "Still Image",
            Lang::Chinese  => "静止图像设置",
        }
    }

    pub fn settings_tab_other(self) -> &'static str {
        match self {
            Lang::Japanese => "その他",
            Lang::English  => "Other",
            Lang::Chinese  => "其他",
        }
    }

    pub fn settings_tab_koma(self) -> &'static str {
        match self {
            Lang::Japanese => "コマ送り",
            Lang::English  => "Panels",
            Lang::Chinese  => "分镜",
        }
    }

    pub fn settings_koma_shrink_section_label(self) -> &'static str {
        match self {
            Lang::Japanese => "超過分の自動縮小",
            Lang::English  => "Auto-shrink overflow",
            Lang::Chinese  => "超出部分自动缩小",
        }
    }

    pub fn settings_koma_shrink_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "数％だけ超過してコマ送りが増えるとき、縦横比を保ったまま縮小して1コマに収めます。ページを開くたびに判定します。",
            Lang::English  => "When a small overflow adds extra panel steps, the page is shrunk (keeping its aspect ratio) so it fits in one panel. Checked every time a page is opened.",
            Lang::Chinese  => "当少量超出导致分镜步数增加时，保持纵横比缩小以适配为一格。每次打开页面时判定。",
        }
    }

    pub fn settings_koma_shrink_x_label(self) -> &'static str {
        match self {
            Lang::Japanese => "横（X）の超過分を自動縮小する",
            Lang::English  => "Auto-shrink horizontal (X) overflow",
            Lang::Chinese  => "自动缩小横向（X）超出部分",
        }
    }

    pub fn settings_koma_shrink_y_label(self) -> &'static str {
        match self {
            Lang::Japanese => "縦（Y）の超過分を自動縮小する",
            Lang::English  => "Auto-shrink vertical (Y) overflow",
            Lang::Chinese  => "自动缩小纵向（Y）超出部分",
        }
    }

    pub fn settings_koma_shrink_x_threshold_label(self) -> &'static str {
        match self {
            Lang::Japanese => "しきい値（窓の幅に対する超過）",
            Lang::English  => "Threshold (overflow relative to window width)",
            Lang::Chinese  => "阈值（相对窗口宽度的超出）",
        }
    }

    pub fn settings_koma_shrink_y_threshold_label(self) -> &'static str {
        match self {
            Lang::Japanese => "しきい値（窓の高さに対する超過）",
            Lang::English  => "Threshold (overflow relative to window height)",
            Lang::Chinese  => "阈值（相对窗口高度的超出）",
        }
    }

    pub fn settings_koma_ask_section_label(self) -> &'static str {
        match self {
            Lang::Japanese => "確認ダイアログ",
            Lang::English  => "Confirmation dialog",
            Lang::Chinese  => "确认对话框",
        }
    }

    pub fn settings_koma_ask_hide_label(self) -> &'static str {
        match self {
            Lang::Japanese => "「超過分を縮小しコマ送り数を最適化しますか？」を表示しない",
            Lang::English  => "Don't show \"Shrink the overflow to optimize panel steps?\"",
            Lang::Chinese  => "不再显示“是否缩小超出部分以优化分镜步数？”",
        }
    }

    pub fn settings_koma_ask_hide_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "（この確認ダイアログは今後のバージョンで動作します）",
            Lang::English  => "(This dialog will take effect in a future version.)",
            Lang::Chinese  => "（该确认对话框将在后续版本中生效。）",
        }
    }

    pub fn settings_tab_debug(self) -> &'static str {
        match self {
            Lang::Japanese => "デバッグ",
            Lang::English  => "Debug",
            Lang::Chinese  => "调试",
        }
    }

    pub fn settings_debug_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "通常は全てOFFのままで問題ありません。不具合報告時など、開発者に依頼された場合のみ有効にしてください。",
            Lang::English  => "Normally leave these all off. Enable them only when a developer asks you to, e.g. while reporting an issue.",
            Lang::Chinese  => "通常保持全部关闭即可。仅在开发者要求时（例如报告问题时）才启用。",
        }
    }

    /// 「DB」タブ: 本体データベースのセクション見出し
    pub fn settings_database_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "本体データベース（評価・タグ付け・お気に入りなど）",
            Lang::English  => "Main database (ratings, tagging, favorites, etc.)",
            Lang::Chinese  => "主数据库（评分、标签、收藏等）",
        }
    }

    pub fn settings_tab_database(self) -> &'static str {
        match self {
            Lang::Japanese => "DB",
            Lang::English  => "DB",
            Lang::Chinese  => "数据库",
        }
    }

    pub fn settings_tag_master_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "タグマスター（カテゴリ・要素の定義）",
            Lang::English  => "Tag master (category and element definitions)",
            Lang::Chinese  => "标签主表（分类和元素的定义）",
        }
    }

    pub fn settings_tag_master_generations_label(self) -> &'static str {
        match self {
            Lang::Japanese => "履歴を残す世代数",
            Lang::English  => "Generations to keep",
            Lang::Chinese  => "保留的版本数",
        }
    }

    pub fn settings_tag_master_generations_value(self, n: u32) -> String {
        match self {
            Lang::Japanese => format!("{n} 世代"),
            Lang::English  => format!("{n} generations"),
            Lang::Chinese  => format!("{n} 个版本"),
        }
    }

    pub fn settings_tag_master_generations_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "タグ管理画面を開いて編集するたびに、開く前の状態が履歴に残ります。履歴から戻すには、タグ管理画面の「ロールバック」を使います。超えた分は古い順に消えます。",
            Lang::English  => "Each time you open the tag manager and edit, the state before opening is kept. To go back, use \"Rollback\" in the tag manager. Older generations beyond this number are deleted first.",
            Lang::Chinese  => "每次打开标签管理并编辑时，打开前的状态会被保留。要恢复请使用标签管理中的“回滚”。超出的部分按从旧到新的顺序删除。",
        }
    }

    pub fn settings_backup_folder_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "バックアップの場所",
            Lang::English  => "Backup location",
            Lang::Chinese  => "备份位置",
        }
    }

    pub fn settings_unconfirmed_retention_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 見つからないファイルの記録を残す日数",
            Lang::English  => "■ Days to keep records of missing files",
            Lang::Chinese  => "■ 找不到的文件记录的保留天数",
        }
    }

    pub fn settings_unconfirmed_retention_value(self, days: u32) -> String {
        match self {
            Lang::Japanese => format!("{days} 日"),
            Lang::English  => format!("{days} days"),
            Lang::Chinese  => format!("{days} 天"),
        }
    }

    pub fn settings_unconfirmed_retention_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイルが見つからなくなっても、評価・タグ・お気に入りなどの記録をこの日数だけ残します（1〜120日）。重複の解決画面の「削除まで」の日数の元です。",
            Lang::English  => "Keeps ratings, tags, favorites, etc. of a file for this many days after it goes missing (1-120). Used for the \"Until removal\" days in the duplicate-resolution screen.",
            Lang::Chinese  => "文件找不到后，评分、标签、收藏等记录会保留这么多天（1-120）。用于重复解决界面中的“距离删除”天数。",
        }
    }

    pub fn settings_idle_thumb_toggle(self) -> &'static str {
        match self {
            Lang::Japanese => "操作が止まっている間に、現在地フォルダのサムネ生成を続ける",
            Lang::English  => "Keep generating thumbnails for the current folder while idle",
            Lang::Chinese  => "操作停止期间，继续生成当前文件夹的缩略图",
        }
    }

    pub fn settings_idle_thumb_wait_label(self) -> &'static str {
        match self {
            Lang::Japanese => "最後の操作から始めるまでの待ち時間",
            Lang::English  => "Wait after the last input before starting",
            Lang::Chinese  => "最后一次操作后开始前的等待时间",
        }
    }

    pub fn settings_idle_thumb_wait_value(self, secs: u32) -> String {
        match self {
            Lang::Japanese => format!("{secs} 秒"),
            Lang::English  => format!("{secs} s"),
            Lang::Chinese  => format!("{secs} 秒"),
        }
    }

    pub fn settings_idle_thumb_while_viewer(self) -> &'static str {
        match self {
            Lang::Japanese => "ビューアーを開いている間も続ける",
            Lang::English  => "Keep going while the viewer window is open",
            Lang::Chinese  => "查看器窗口打开时也继续",
        }
    }

    pub fn settings_idle_thumb_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "画面に出ていない分のサムネを、1件ずつ先に作って貯めておきます。操作を再開すると新しい生成を止めます。外付けHDDなどでは、操作の再開直後に一瞬重く感じることがあります。ビューアーを開いている間も続けると、本のページ読み込みとディスクを取り合います。",
            Lang::English  => "Thumbnails not yet on screen are generated one at a time and cached in advance. New generation stops as soon as you resume working. On external HDDs and similar, things may feel briefly slow right after you resume. Continuing while the viewer is open competes with page loading for the disk.",
            Lang::Chinese  => "逐个预先生成尚未显示在屏幕上的缩略图并缓存。恢复操作后会立即停止新的生成。在外置硬盘等设备上，恢复操作的瞬间可能会略有卡顿。查看器打开时继续生成，会与书页加载争用磁盘。",
        }
    }

    pub fn settings_backup_generations_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ バックアップを残す世代数",
            Lang::English  => "■ Backup generations to keep",
            Lang::Chinese  => "■ 备份保留的份数",
        }
    }

    pub fn settings_backup_generations_value(self, n: u32) -> String {
        match self {
            Lang::Japanese => format!("{n} 世代"),
            Lang::English  => format!("{n} generations"),
            Lang::Chinese  => format!("{n} 份"),
        }
    }

    pub fn settings_backup_generations_list_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "バックアップの世代",
            Lang::English  => "Backup generations",
            Lang::Chinese  => "备份列表",
        }
    }

    pub fn settings_backup_generations_none(self) -> &'static str {
        match self {
            Lang::Japanese => "バックアップはまだありません",
            Lang::English  => "No backups yet",
            Lang::Chinese  => "暂无备份",
        }
    }

    pub fn settings_backup_generations_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "「今すぐバックアップ」や、掃除でデータベースを書き換える直前に作られます。世代数を超えた古いものは自動で削除されます。移行前の自動バックアップは世代に数えず、削除しません。",
            Lang::English  => "Created by \"Back up now\" and just before cleanups rewrite the database. Older ones beyond the limit are deleted automatically. The automatic pre-migration backup is not counted and is never deleted.",
            Lang::Chinese  => "通过“立即备份”以及清理改写数据库之前创建。超出份数的旧备份会自动删除。迁移前的自动备份不计入份数，也不会被删除。",
        }
    }

    pub fn settings_backup_now_button(self) -> &'static str {
        match self {
            Lang::Japanese => "今すぐバックアップ",
            Lang::English  => "Back up now",
            Lang::Chinese  => "立即备份",
        }
    }

    pub fn settings_backup_done_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "バックアップを作成しました",
            Lang::English  => "Backup created",
            Lang::Chinese  => "已创建备份",
        }
    }

    pub fn settings_backup_failed_toast(self, reason: &str) -> String {
        match self {
            Lang::Japanese => format!("バックアップ操作に失敗しました: {reason}"),
            Lang::English  => format!("Backup operation failed: {reason}"),
            Lang::Chinese  => format!("备份操作失败：{reason}"),
        }
    }

    pub fn settings_backup_restore_button(self) -> &'static str {
        match self {
            Lang::Japanese => "この世代に戻す",
            Lang::English  => "Restore this",
            Lang::Chinese  => "恢复到此备份",
        }
    }

    pub fn settings_backup_restore_pending(self) -> &'static str {
        match self {
            Lang::Japanese => "復元が予約されています。アプリを再起動すると反映されます。",
            Lang::English  => "A restore is scheduled. It takes effect when the app is restarted.",
            Lang::Chinese  => "已预约恢复，重启应用后生效。",
        }
    }

    pub fn settings_backup_restore_cancel(self) -> &'static str {
        match self {
            Lang::Japanese => "予約を取り消す",
            Lang::English  => "Cancel the restore",
            Lang::Chinese  => "取消预约",
        }
    }

    pub fn settings_backup_restore_cancelled_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "復元の予約を取り消しました",
            Lang::English  => "Restore cancelled",
            Lang::Chinese  => "已取消恢复预约",
        }
    }

    pub fn settings_backup_restore_confirm_title(self) -> &'static str {
        match self {
            Lang::Japanese => "データベースを復元",
            Lang::English  => "Restore database",
            Lang::Chinese  => "恢复数据库",
        }
    }

    pub fn settings_backup_restore_confirm_body(self, when: &str) -> String {
        match self {
            Lang::Japanese => format!("{when} のバックアップに戻します。アプリの再起動時に反映され、それ以降の評価・タグ・お気に入りなどの変更は失われます。復元前のデータベースは退避として保存されます。"),
            Lang::English  => format!("The database will be restored to the backup from {when}. It takes effect when the app restarts, and changes made since then (ratings, tags, favorites, etc.) will be lost. The current database is kept as a pre-restore copy."),
            Lang::Chinese  => format!("将恢复到 {when} 的备份。重启应用后生效，此后的评分、标签、收藏等更改将丢失。恢复前的数据库会作为备份保留。"),
        }
    }

    pub fn settings_backup_restore_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "復元を予約する",
            Lang::English  => "Schedule restore",
            Lang::Chinese  => "预约恢复",
        }
    }

    pub fn settings_backup_restore_requested_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "復元を予約しました。アプリを再起動すると反映されます",
            Lang::English  => "Restore scheduled. It takes effect when the app is restarted",
            Lang::Chinese  => "已预约恢复，重启应用后生效",
        }
    }

    pub fn identity_sweep_done_toast(self, deleted: usize, with_data: usize) -> String {
        match self {
            Lang::Japanese => format!("見つからないまま期限が来たファイルの記録を {deleted} 件整理しました（うち評価・タグ等が付いていたもの {with_data} 件）"),
            Lang::English  => format!("Cleaned up {deleted} expired records of missing files ({with_data} of them had ratings, tags, etc.)"),
            Lang::Chinese  => format!("已清理 {deleted} 条已到期的缺失文件记录（其中 {with_data} 条带有评分、标签等）"),
        }
    }

    pub fn identity_sweep_backup_failed_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "データベースのバックアップに失敗したため、古い記録の整理を見送りました",
            Lang::English  => "Skipped cleaning up old records because the database backup failed",
            Lang::Chinese  => "由于数据库备份失败，已跳过旧记录的清理",
        }
    }

    pub fn settings_unreachable_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 追えない記録の掃除",
            Lang::English  => "■ Clean up unreachable records",
            Lang::Chinese  => "■ 清理找不到的记录",
        }
    }

    pub fn settings_unreachable_button(self) -> &'static str {
        match self {
            Lang::Japanese => "追えない記録を掃除…",
            Lang::English  => "Clean up unreachable records…",
            Lang::Chinese  => "清理找不到的记录…",
        }
    }

    pub fn settings_unreachable_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "ファイルが見つからなくなった記録（評価・タグ・お気に入りなど）を、保持日数を待たずに今すぐ削除します。実行前に内容を確認できます。",
            Lang::English  => "Deletes records (ratings, tags, favorites, etc.) of files that can no longer be found, right now, without waiting for the retention period. You can review them before anything is deleted.",
            Lang::Chinese  => "不等保留天数，立即删除找不到文件的记录（评分、标签、收藏等）。删除前可先确认内容。",
        }
    }

    pub fn unreachable_scanning_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "記録を確認しています…",
            Lang::English  => "Checking records…",
            Lang::Chinese  => "正在检查记录…",
        }
    }

    pub fn unreachable_none_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "掃除する記録はありませんでした",
            Lang::English  => "There were no records to clean up",
            Lang::Chinese  => "没有需要清理的记录",
        }
    }

    pub fn unreachable_cleaning_toast(self) -> &'static str {
        match self {
            Lang::Japanese => "記録を削除しています…",
            Lang::English  => "Deleting records…",
            Lang::Chinese  => "正在删除记录…",
        }
    }

    pub fn unreachable_confirm_title(self) -> &'static str {
        match self {
            Lang::Japanese => "追えない記録の掃除",
            Lang::English  => "Clean up unreachable records",
            Lang::Chinese  => "清理找不到的记录",
        }
    }

    pub fn unreachable_confirm_warning(self) -> &'static str {
        match self {
            Lang::Japanese => "移動しただけのファイルの記録も消えます。移動先のフォルダを一度開くと記録を引き継げるので、心当たりがあれば先に開いてください。実体のないお気に入りも消えます。評価・タグ等が付いた記録を消す前に、データベースのバックアップを自動で取ります。",
            Lang::English  => "Records of files that were merely moved are deleted too. Opening the destination folder once carries the records over, so open it first if that applies. Favorites without a file are deleted as well. A database backup is taken automatically before records with ratings, tags, etc. are deleted.",
            Lang::Chinese  => "仅被移动的文件的记录也会被删除。打开一次目标文件夹即可继承记录，如有此情况请先打开。没有实体文件的收藏也会被删除。删除带有评分、标签等的记录之前，会自动备份数据库。",
        }
    }

    pub fn unreachable_offline_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "今つながっていないドライブ（初期は対象外）",
            Lang::English  => "Drives that are not connected now (excluded by default)",
            Lang::Chinese  => "当前未连接的驱动器（默认不包含）",
        }
    }

    pub fn unreachable_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "削除する",
            Lang::English  => "Delete",
            Lang::Chinese  => "删除",
        }
    }

    pub fn unreachable_confirm_body(self, total: usize, favorite: usize, with_data: usize, blank: usize) -> String {
        match self {
            Lang::Japanese => format!("ファイルが見つからない記録 {total} 件を削除します（元に戻せません）。\n・お気に入り: {favorite} 件\n・評価・タグ等が付いたもの: {with_data} 件\n・何も付いていないもの: {blank} 件"),
            Lang::English  => format!("Deletes {total} records of files that can't be found (cannot be undone).\n- Favorites: {favorite}\n- With ratings, tags, etc.: {with_data}\n- With nothing attached: {blank}"),
            Lang::Chinese  => format!("将删除 {total} 条找不到文件的记录（无法撤销）。\n・收藏：{favorite} 条\n・带有评分、标签等：{with_data} 条\n・无任何附加内容：{blank} 条"),
        }
    }

    pub fn unreachable_offline_check(self, volume: &str, count: usize) -> String {
        match self {
            Lang::Japanese => format!("{volume}（{count} 件）も対象にする"),
            Lang::English  => format!("Include {volume} ({count})"),
            Lang::Chinese  => format!("也包含 {volume}（{count} 条）"),
        }
    }

    pub fn unreachable_done_toast(self, deleted: usize, with_data: usize) -> String {
        match self {
            Lang::Japanese => format!("追えない記録を {deleted} 件削除しました（うち評価・タグ・お気に入り付き {with_data} 件）"),
            Lang::English  => format!("Deleted {deleted} unreachable records ({with_data} of them had ratings, tags, or favorites)"),
            Lang::Chinese  => format!("已删除 {deleted} 条找不到的记录（其中 {with_data} 条带有评分、标签或收藏）"),
        }
    }

    pub fn settings_backup_folder_label(self) -> &'static str {
        self.idres_pick("データベースのバックアップ", "Database backup", "数据库备份")
    }

    pub fn settings_backup_folder_open(self) -> &'static str {
        self.idres_pick("バックアップフォルダを開く", "Open backup folder", "打开备份文件夹")
    }

    pub fn settings_backup_folder_none(self) -> &'static str {
        self.idres_pick("バックアップはまだありません", "No backup has been made yet", "尚无备份")
    }

    pub fn settings_backup_folder_explain(self) -> &'static str {
        self.idres_pick(
            "ファイルを内容で管理する新方式へ移行する前に、データベース（nekoviewer_spread.redb）を自動でコピーしたものが入っています。旧バージョンへ戻す場合は、アプリを閉じてから、設定フォルダの nekoviewer_spread.redb をこのコピーで置き換えてください。",
            "Contains an automatic copy of the database (nekoviewer_spread.redb) made before moving to the new method that manages files by content. To go back to an older version, close the app and replace nekoviewer_spread.redb in the settings folder with this copy.",
            "这里保存着迁移到按文件内容管理的新方式之前，自动复制的数据库（nekoviewer_spread.redb）。要回到旧版本时，请先关闭应用，再用此副本替换设置文件夹中的 nekoviewer_spread.redb。",
        )
    }

    pub fn settings_debug_log_perf(self) -> &'static str {
        match self {
            Lang::Japanese => "パフォーマンス計測ログ（ページ読み込み時間など）",
            Lang::English  => "Performance log (page load timing, etc.)",
            Lang::Chinese  => "性能测量日志（页面加载耗时等）",
        }
    }

    pub fn settings_debug_log_key(self) -> &'static str {
        match self {
            Lang::Japanese => "キーイベント・スクロールの入力ログ",
            Lang::English  => "Key/scroll input log",
            Lang::Chinese  => "按键与滚动输入日志",
        }
    }

    pub fn settings_debug_log_common(self) -> &'static str {
        match self {
            Lang::Japanese => "起動・初期化など共通ログ",
            Lang::English  => "Common log (startup/initialization, etc.)",
            Lang::Chinese  => "启动、初始化等通用日志",
        }
    }

    pub fn settings_decode_threads_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ページデコードの並列スレッド数",
            Lang::English  => "Parallel page-decode threads",
            Lang::Chinese  => "页面解码并行线程数",
        }
    }

    pub fn settings_decode_threads_manual_toggle(self) -> &'static str {
        match self {
            Lang::Japanese => "手動で指定する（既定は自動：論理コア数の半分）",
            Lang::English  => "Set manually (default: automatic, half the logical cores)",
            Lang::Chinese  => "手动指定（默认自动：逻辑核心数的一半）",
        }
    }

    pub fn settings_decode_threads_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "通常は自動のままで問題ありません。増やすとデコードは速くなりますがCPU/メモリ負荷も増えます。",
            Lang::English  => "Normally leave this automatic. Increasing it speeds up decoding but also raises CPU/memory load.",
            Lang::Chinese  => "通常保持自动即可。增大数值可加快解码，但会提高CPU/内存负载。",
        }
    }

    #[cfg(windows)]
    pub fn settings_tab_windows(self) -> &'static str {
        match self {
            Lang::Japanese => "Windows",
            Lang::English  => "Windows",
            Lang::Chinese  => "Windows",
        }
    }

    #[cfg(windows)]
    pub fn settings_windows_context_menu_label(self) -> &'static str {
        match self {
            Lang::Japanese => "エクスプローラーの右クリックメニュー",
            Lang::English  => "Explorer right-click menu",
            Lang::Chinese  => "资源管理器右键菜单",
        }
    }

    #[cfg(windows)]
    pub fn settings_windows_context_menu_desc(self) -> &'static str {
        match self {
            Lang::Japanese => "対応するファイル（画像/アーカイブ）とフォルダの右クリックメニューに「Nekoviewerで開く」を追加します。",
            Lang::English  => "Adds \"Open with Nekoviewer\" to the right-click menu for supported files (images/archives) and folders.",
            Lang::Chinese  => "在支持的文件（图片/压缩包）和文件夹的右键菜单中添加“用Nekoviewer打开”。",
        }
    }

    #[cfg(windows)]
    pub fn settings_windows_register_button(self) -> &'static str {
        match self {
            Lang::Japanese => "登録",
            Lang::English  => "Register",
            Lang::Chinese  => "注册",
        }
    }

    #[cfg(windows)]
    pub fn settings_windows_unregister_button(self) -> &'static str {
        match self {
            Lang::Japanese => "削除",
            Lang::English  => "Remove",
            Lang::Chinese  => "删除",
        }
    }

    #[cfg(windows)]
    pub fn settings_windows_status_registered(self) -> &'static str {
        match self {
            Lang::Japanese => "登録済み",
            Lang::English  => "Registered",
            Lang::Chinese  => "已注册",
        }
    }

    #[cfg(windows)]
    pub fn settings_windows_status_not_registered(self) -> &'static str {
        match self {
            Lang::Japanese => "未登録",
            Lang::English  => "Not registered",
            Lang::Chinese  => "未注册",
        }
    }

    #[cfg(windows)]
    pub fn settings_windows_register_failed(self, detail: &str) -> String {
        match self {
            Lang::Japanese => format!("登録に失敗: {detail}"),
            Lang::English  => format!("Registration failed: {detail}"),
            Lang::Chinese  => format!("注册失败: {detail}"),
        }
    }

    #[cfg(windows)]
    pub fn settings_windows_unregister_failed(self, detail: &str) -> String {
        match self {
            Lang::Japanese => format!("削除に失敗: {detail}"),
            Lang::English  => format!("Removal failed: {detail}"),
            Lang::Chinese  => format!("删除失败: {detail}"),
        }
    }

    pub fn settings_tab_viewer(self) -> &'static str {
        match self {
            Lang::Japanese => "ビューアー",
            Lang::English  => "Viewer",
            Lang::Chinese  => "查看器",
        }
    }

    pub fn settings_tab_slideshow(self) -> &'static str {
        match self {
            Lang::Japanese => "スライドショー",
            Lang::English  => "Slideshow",
            Lang::Chinese  => "幻灯片放映",
        }
    }

    /// スライドショータブの大項目見出し。通常時とスライドショー実行中でトランジション
    /// 設定（種類・遷移時間）を独立して選べるようセクション分けする。
    pub fn settings_slideshow_normal_section_label(self) -> &'static str {
        match self {
            Lang::Japanese => "通常時のトランジション設定",
            Lang::English  => "Normal transition settings",
            Lang::Chinese  => "平时转场设置",
        }
    }

    pub fn settings_slideshow_active_section_label(self) -> &'static str {
        match self {
            Lang::Japanese => "スライドショー時のトランジション設定",
            Lang::English  => "Slideshow transition settings",
            Lang::Chinese  => "幻灯片放映时转场设置",
        }
    }

    pub fn settings_transition_none(self) -> &'static str {
        match self {
            Lang::Japanese => "なし（即時切り替え）",
            Lang::English  => "None (instant)",
            Lang::Chinese  => "无（立即切换）",
        }
    }

    pub fn settings_transition_horizontal_slide(self) -> &'static str {
        match self {
            Lang::Japanese => "横スライド",
            Lang::English  => "Horizontal slide",
            Lang::Chinese  => "横向滑动",
        }
    }

    pub fn settings_transition_cross_fade(self) -> &'static str {
        match self {
            Lang::Japanese => "クロスフェード",
            Lang::English  => "Cross-fade",
            Lang::Chinese  => "交叉淡化",
        }
    }

    pub fn settings_transition_clockwise_wipe(self) -> &'static str {
        match self {
            Lang::Japanese => "時計回りワイプ",
            Lang::English  => "Clockwise wipe",
            Lang::Chinese  => "顺时针擦除",
        }
    }

    pub fn settings_transition_duration_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 遷移時間",
            Lang::English  => "■ Transition duration",
            Lang::Chinese  => "■ 转场时长",
        }
    }

    pub fn settings_transition_duration_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "トランジションが完了するまでの時間(ms)です。全種類共通です。",
            Lang::English  => "Time (ms) for the transition to complete. Shared by all transition types.",
            Lang::Chinese  => "转场完成所需的时间(ms)。所有类型共用。",
        }
    }

    pub fn settings_slideshow_interval_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ スライドショー間隔",
            Lang::English  => "■ Slideshow interval",
            Lang::Chinese  => "■ 幻灯片间隔",
        }
    }

    pub fn settings_slideshow_interval_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "自動でページ送りするまでの待機時間です。",
            Lang::English  => "Time to wait before automatically turning to the next page.",
            Lang::Chinese  => "自动翻页前的等待时间。",
        }
    }

    pub fn settings_slideshow_manual_behavior_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 手動ページ送り時の挙動",
            Lang::English  => "■ On manual page turn",
            Lang::Chinese  => "■ 手动翻页时的行为",
        }
    }

    pub fn settings_slideshow_manual_behavior_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "スライドショー中にユーザーが手動でページを送った場合の扱いです。",
            Lang::English  => "What happens when the user manually turns a page during a slideshow.",
            Lang::Chinese  => "幻灯片放映中用户手动翻页时的处理方式。",
        }
    }

    pub fn settings_slideshow_manual_behavior_reset(self) -> &'static str {
        match self {
            Lang::Japanese => "タイマーをリセットして\nスライドショーを継続させる",
            Lang::English  => "Reset the timer and\ncontinue the slideshow",
            Lang::Chinese  => "重置计时器\n继续幻灯片放映",
        }
    }

    pub fn settings_slideshow_manual_behavior_stop(self) -> &'static str {
        match self {
            Lang::Japanese => "手動操作がされた時点で\nスライドショーを停止させる",
            Lang::English  => "Stop the slideshow\non manual operation",
            Lang::Chinese  => "手动操作时\n停止幻灯片放映",
        }
    }

    /// タブ内の大項目見出し。■は個々の設定項目(即時反映マーク)専用の記号なので、
    /// 見出し自体には付けず、呼び出し側で太字・大きめフォントにして区別する
    /// （settings_legend の凡例と衝突させないため）。
    pub fn settings_thumbbar_section_label(self) -> &'static str {
        match self {
            Lang::Japanese => "アーカイブ内サムネイル",
            Lang::English  => "In-archive thumbnails",
            Lang::Chinese  => "压缩包内缩略图",
        }
    }

    pub fn settings_thumbbar_pos_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ サムネイルバー配置",
            Lang::English  => "■ Thumbnail bar position",
            Lang::Chinese  => "■ 缩略图栏位置",
        }
    }

    pub fn settings_thumbbar_pos_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "ビューアー画面を軸とした表示位置です。単一ファイル、または1ファイルのみ格納するアーカイブでは、この設定に関わらず表示しません。",
            Lang::English  => "Where the thumbnail bar sits relative to the viewer. Hidden regardless of this setting for a single file, or an archive that contains only one file.",
            Lang::Chinese  => "以查看器画面为基准的显示位置。对于单个文件，或仅包含1个文件的压缩包，无论此设置如何都不会显示。",
        }
    }

    pub fn settings_thumbbar_pos_left(self) -> &'static str {
        match self {
            Lang::Japanese => "左側縦",
            Lang::English  => "Left (vertical)",
            Lang::Chinese  => "左侧竖排",
        }
    }

    pub fn settings_thumbbar_pos_right(self) -> &'static str {
        match self {
            Lang::Japanese => "右側縦",
            Lang::English  => "Right (vertical)",
            Lang::Chinese  => "右侧竖排",
        }
    }

    pub fn settings_thumbbar_pos_top(self) -> &'static str {
        match self {
            Lang::Japanese => "上部横",
            Lang::English  => "Top (horizontal)",
            Lang::Chinese  => "顶部横排",
        }
    }

    pub fn settings_thumbbar_pos_bottom(self) -> &'static str {
        match self {
            Lang::Japanese => "下部横",
            Lang::English  => "Bottom (horizontal)",
            Lang::Chinese  => "底部横排",
        }
    }

    pub fn settings_thumbbar_pos_none(self) -> &'static str {
        match self {
            Lang::Japanese => "表示なし",
            Lang::English  => "Hidden",
            Lang::Chinese  => "不显示",
        }
    }

    pub fn settings_thumbbar_size_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ サムネ長辺サイズ",
            Lang::English  => "■ Thumbnail long-edge size",
            Lang::Chinese  => "■ 缩略图长边尺寸",
        }
    }

    pub fn settings_thumbbar_size_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "サムネイルバーに並ぶサムネイル1枚の長辺サイズ（px）です。",
            Lang::English  => "Long-edge size (px) of each thumbnail in the bar.",
            Lang::Chinese  => "缩略图栏中每个缩略图长边的尺寸（px）。",
        }
    }

    pub fn settings_thumbbar_idle_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 自動非表示までの待機時間",
            Lang::English  => "■ Auto-hide delay",
            Lang::Chinese  => "■ 自动隐藏等待时间",
        }
    }

    pub fn settings_thumbbar_idle_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "ページ操作が停滞してからサムネイルバーを消すまでの待機時間です。0 = 常時表示です。",
            Lang::English  => "How long to wait after page navigation stops before hiding the thumbnail bar. 0 = always shown.",
            Lang::Chinese  => "翻页操作停止后到隐藏缩略图栏为止的等待时间。0 = 始终显示。",
        }
    }

    pub fn settings_thumbbar_idle_always(self) -> &'static str {
        match self {
            Lang::Japanese => "常時表示",
            Lang::English  => "Always shown",
            Lang::Chinese  => "始终显示",
        }
    }

    pub fn settings_thumbbar_marker_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 現在地マーカー色 (RGBA)",
            Lang::English  => "■ Current-position marker color (RGBA)",
            Lang::Chinese  => "■ 当前位置标记颜色 (RGBA)",
        }
    }

    pub fn settings_thumbbar_marker_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "サムネイルバー上で現在表示中のページ（見開きなら2枚とも）に重ねる半透明ボックスの色です。",
            Lang::English  => "Color of the translucent box overlaid on the currently viewed page(s) in the thumbnail bar (both pages when in spread mode).",
            Lang::Chinese  => "叠加在缩略图栏中当前显示页面（跨页时为两页）上的半透明方块颜色。",
        }
    }

    pub fn settings_exif_orientation_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ Exif Orientationによる自動回転",
            Lang::English  => "■ Auto-rotate via Exif Orientation",
            Lang::Chinese  => "■ 根据Exif Orientation自动旋转",
        }
    }

    pub fn settings_near_unity_skip_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 等倍に近い縮小をGPUに任せる（高速表示）",
            Lang::English  => "■ Let the GPU downscale near-1:1 pages (faster display)",
            Lang::Chinese  => "■ 接近原尺寸的缩小交给GPU（加速显示）",
        }
    }

    pub fn settings_near_unity_skip_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "ON（既定）にすると、表示サイズが元画像の85%以上のページは、CPUで縮小せず元の大きさのままGPUが縮めます。1ページあたり6〜15ms速くなるが、縮小の画質が「画像フィルター」ではなくGPUの補間になります。基準解像度が「ウィンドウ追従」の通常表示のみに効き、原寸・虫眼鏡・サムネイルには影響しません。",
            Lang::English  => "When on (default), pages whose display size is 85% or more of the source are not downscaled on the CPU; the GPU shrinks them instead. This saves 6-15 ms per page, but the downscale quality comes from GPU interpolation rather than the image filter. Applies only to normal display with the base resolution set to \"Follow window size\"; actual size, magnifier and thumbnails are unaffected.",
            Lang::Chinese  => "开启（默认）后，显示尺寸达到原图85%以上的页面不再由CPU缩小，而是保持原尺寸由GPU缩小。每页可加速6-15毫秒，但缩小画质将由GPU插值而非“图像滤镜”决定。仅对基准分辨率为“跟随窗口”的普通显示有效，不影响原尺寸、放大镜和缩略图。",
        }
    }

    pub fn settings_exif_orientation_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "OFFにすると、画像に埋め込まれたExif Orientationタグ（誤って付与されている場合を含む）を無視して表示します。ビューアーのみに効き、サムネイルには影響しません。",
            Lang::English  => "When off, the Exif Orientation tag embedded in images (including incorrectly-tagged ones) is ignored when displaying. Affects the viewer only, not thumbnails.",
            Lang::Chinese  => "关闭后，显示时将忽略图像内嵌的Exif Orientation标签（包括错误标签）。仅影响查看器，不影响缩略图。",
        }
    }

    /// ダイアログ下部に1回だけ出す凡例。全項目に■が付き、[反映]後に次回起動が必要な
    /// 項目だけ■の直後に※も付く（■ ※<ラベル>）。
    pub fn settings_legend(self) -> &'static str {
        match self {
            Lang::Japanese => "■ ←通常の設定項目マーク、これは変更保存で即時反映されます\n■※ ←保存しても反映されるのは次回起動後の項目マーク",
            Lang::English  => "■ ← Normal setting, applied immediately when saved\n■※ ← Saved now, but only takes effect after restarting the app",
            Lang::Chinese  => "■ ←普通设置项标记，保存后立即生效\n■※ ←保存后仍需重启才能生效的项目标记",
        }
    }

    pub fn settings_base_resolution_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ ベース解像度",
            Lang::English  => "■ Base resolution",
            Lang::Chinese  => "■ 基础分辨率",
        }
    }

    pub fn settings_base_resolution_actual(self) -> &'static str {
        match self {
            Lang::Japanese => "原寸",
            Lang::English  => "Original size",
            Lang::Chinese  => "原始尺寸",
        }
    }

    pub fn settings_base_resolution_follow_window(self) -> &'static str {
        match self {
            Lang::Japanese => "ウィンドウ追従",
            Lang::English  => "Follow window size",
            Lang::Chinese  => "跟随窗口",
        }
    }

    pub fn settings_base_resolution_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "「ウィンドウ追従」は、ビューアー窓のリサイズやズーム切替に合わせて表示解像度で再デコードします。「原寸」は縦横比を保ったまま、下の「原寸時に許容する最大長辺幅」に収まる解像度で保持します（無制限ではありません）。",
            Lang::English  => "\"Follow window size\" re-decodes images to match the viewer window's size on resize/zoom changes. \"Original size\" keeps the file's resolution (aspect ratio preserved) up to the \"Max long edge for original size\" limit below — not truly unlimited.",
            Lang::Chinese  => "「跟随窗口」会在调整查看器窗口大小或切换缩放时,按显示分辨率重新解码。「原始尺寸」在保持宽高比的前提下，保留不超过下方「原始尺寸下允许的最大长边」的分辨率（并非无限制）。",
        }
    }

    pub fn settings_debounce_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 再デコードのデバウンス時間",
            Lang::English  => "■ Redecode debounce delay",
            Lang::Chinese  => "■ 重新解码防抖延迟",
        }
    }

    pub fn settings_debounce_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "「ウィンドウ追従」時、リサイズ操作が止まってから再デコードを発火するまでの待ち時間です。短いほど追従が速いが、リサイズ中の再デコード回数が増えます。",
            Lang::English  => "When following window size, the delay after resizing stops before a redecode fires. Shorter values react faster but redecode more often while resizing.",
            Lang::Chinese  => "在「跟随窗口」模式下，从停止调整大小到触发重新解码之间的等待时间。数值越短响应越快，但调整过程中重新解码的次数也会增加。",
        }
    }

    pub fn settings_cache_system_ram(self, mb: u64) -> String {
        match self {
            Lang::Japanese => format!("システム最大RAM: {mb} MB （指定最大サイズは最大量の50%）"),
            Lang::English  => format!("System RAM: {mb} MB (the max you can specify is 50% of this)"),
            Lang::Chinese  => format!("系统最大内存: {mb} MB （可指定的最大值为该值的50%）"),
        }
    }

    pub fn settings_cache_manual_toggle(self) -> &'static str {
        match self {
            Lang::Japanese => "■ ※ 手動でキャッシュ上限を指定する",
            Lang::English  => "■ ※ Manually set the cache limit",
            Lang::Chinese  => "■ ※ 手动指定缓存上限",
        }
    }

    pub fn settings_cache_manual_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "このアプリが使ってよいキャッシュ合計（ページキャッシュ+ファイルキャッシュ）の上限です。チェックを外すとシステムRAMの30%を自動で使います。内訳はページ70%・ファイル30%に自動配分されます。",
            Lang::English  => "The total cache limit (page cache + file cache) this app may use. Unchecked = automatically uses 30% of system RAM. Split 70% page / 30% file internally.",
            Lang::Chinese  => "本应用可使用的缓存总量上限（页面缓存+文件缓存）。取消勾选则自动使用系统RAM的30%。内部按页面70%／文件30%自动分配。",
        }
    }

    pub fn settings_cache_over_budget(self) -> &'static str {
        match self {
            Lang::Japanese => "キャッシュサイズ合計がシステム最大RAMの50%を超えています、適用されません",
            Lang::English  => "Total cache size exceeds 50% of system RAM and will not be applied",
            Lang::Chinese  => "缓存总量超过了系统最大内存的50%，不会被应用",
        }
    }

    pub fn settings_max_decode_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ ※ 原寸時に許容する最大長辺幅",
            Lang::English  => "■ ※ Max long edge for original size",
            Lang::Chinese  => "■ ※ 原始尺寸下允许的最大长边",
        }
    }

    pub fn settings_max_decode_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "「原寸」モードの実体はこの値です。画像の長辺がここで指定した px を超える場合、縦横比を保ったまま長辺がこの値に収まるよう縮小します（短辺は比率に応じて自動的に決まります）。メモリ使用量の暴走を防ぐための上限で、通常は変更不要です。",
            Lang::English  => "This value defines what \"Original size\" mode actually means: if an image's long edge exceeds this many px, it's downscaled so the long edge fits this value, aspect ratio preserved (the short edge follows proportionally). Prevents runaway memory use; usually no need to change.",
            Lang::Chinese  => "「原始尺寸」模式的实际含义就是这个值：当图像长边超过此处指定的px时，将保持宽高比缩小，使长边收敛到该值（短边按比例自动决定）。用于防止内存占用失控，通常无需更改。",
        }
    }

    pub fn settings_text_page_enabled(self) -> &'static str {
        match self {
            Lang::Japanese => "アーカイブ内のTXTを画像ページとして開く（zip/cbz）",
            Lang::English  => "Open TXT files inside archives as image pages (zip/cbz)",
            Lang::Chinese  => "将压缩包内的 TXT 作为图片页打开（zip/cbz）",
        }
    }

    pub fn settings_text_page_height_label(self) -> &'static str {
        match self {
            Lang::Japanese => "TXTページの高さ上限",
            Lang::English  => "TXT page height limit",
            Lang::Chinese  => "TXT 页高度上限",
        }
    }

    pub fn settings_text_page_truncate(self) -> &'static str {
        match self {
            Lang::Japanese => "超えたら切り詰める",
            Lang::English  => "Truncate when exceeded",
            Lang::Chinese  => "超出时截断",
        }
    }

    pub fn settings_text_page_split(self) -> &'static str {
        match self {
            Lang::Japanese => "超えたらページ分割する",
            Lang::English  => "Split into pages when exceeded",
            Lang::Chinese  => "超出时分页",
        }
    }

    pub fn settings_text_page_read_limit_label(self) -> &'static str {
        match self {
            Lang::Japanese => "TXTの読み込み上限サイズ（超えた分は読まない）",
            Lang::English  => "TXT read size limit (the rest is not read)",
            Lang::Chinese  => "TXT 读取大小上限（超出部分不读取）",
        }
    }

    pub fn settings_text_page_count(self) -> &'static str {
        match self {
            Lang::Japanese => "リストのページ数にTXTページを含める",
            Lang::English  => "Include TXT pages in the list's page count",
            Lang::Chinese  => "列表页数中包含 TXT 页",
        }
    }

    pub fn settings_text_page_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "TXTは横書き・等幅の白地黒文字で画像化します。ページ分割は一覧取得時に本文を読みます。変更は次に開くアーカイブから効きます。",
            Lang::English  => "TXT is rendered as horizontal monospace black-on-white text. Splitting reads the text when the list is built. Changes apply to archives opened afterwards.",
            Lang::Chinese  => "TXT 以横排等宽的白底黑字渲染。分页会在生成列表时读取正文。更改对之后打开的压缩包生效。",
        }
    }

    pub fn settings_thumb_size_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ サムネイルサイズ",
            Lang::English  => "■ Thumbnail size",
            Lang::Chinese  => "■ 缩略图尺寸",
        }
    }

    pub fn settings_thumb_size_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "グリッド表示と新規生成に使うサムネイル長辺サイズ（px）です。",
            Lang::English  => "Long-edge size (px) used for grid display and newly generated thumbnails.",
            Lang::Chinese  => "用于网格显示和新生成缩略图的长边尺寸（px）。",
        }
    }

    pub fn settings_resize_filter_viewer_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ ※ リサイズフィルタ（ビューアー用）",
            Lang::English  => "■ ※ Resize filter (viewer)",
            Lang::Chinese  => "■ ※ 缩放滤镜（查看器用）",
        }
    }

    pub fn settings_resize_filter_thumb_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ ※ リサイズフィルタ（サムネ用）",
            Lang::English  => "■ ※ Resize filter (thumbnails)",
            Lang::Chinese  => "■ ※ 缩放滤镜（缩略图用）",
        }
    }

    pub fn settings_show_hidden_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 隠しファイルを表示する",
            Lang::English  => "■ Show hidden files",
            Lang::Chinese  => "■ 显示隐藏文件",
        }
    }

    pub fn settings_ring_bounds_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ ※ リングバッファの先読み枚数（下限〜上限）",
            Lang::English  => "■ ※ Ring buffer prefetch frames (min - max)",
            Lang::Chinese  => "■ ※ 环形缓冲区预读帧数（下限～上限）",
        }
    }

    pub fn settings_ring_min_label(self) -> &'static str {
        match self {
            Lang::Japanese => "下限",
            Lang::English  => "Min",
            Lang::Chinese  => "下限",
        }
    }

    pub fn settings_ring_max_label(self) -> &'static str {
        match self {
            Lang::Japanese => "上限",
            Lang::English  => "Max",
            Lang::Chinese  => "上限",
        }
    }

    pub fn settings_ring_bounds_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "GIF/APNG/AVIF/WebPアニメーションを逐次デコードする際、メモリに保持しておくフレーム数の範囲です。多いほど滑らかだがメモリを消費します。",
            Lang::English  => "The range of frames kept in memory while sequentially decoding GIF/APNG/AVIF/WebP animations. More frames play smoother but use more memory.",
            Lang::Chinese  => "逐帧解码GIF/APNG/AVIF/WebP动画时，保留在内存中的帧数范围。数值越大播放越流畅，但内存占用也越高。",
        }
    }

    pub fn settings_anim_frame_hard_limit_label(self) -> &'static str {
        match self {
            Lang::Japanese => "アニメ1フレームあたりの生デコードサイズ上限",
            Lang::English  => "Per-frame raw decode size limit for animations",
            Lang::Chinese  => "动画单帧原始解码大小上限",
        }
    }

    pub fn settings_anim_frame_hard_limit_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "同一アニメ内で解像度が異常に大きいフレームに遭遇した際、そのフレームだけ縮小して再生を継続します。一般的な解像度（4K級まで）は約34MBに収まるため、通常は既定のままで問題ません。",
            Lang::English  => "If a frame in an animation has an unusually large resolution, only that frame is downscaled to keep playback going. Typical resolutions (up to 4K) fit within ~34MB, so the default is usually fine.",
            Lang::Chinese  => "当同一动画中出现分辨率异常大的帧时，仅缩小该帧以继续播放。常见分辨率（最高4K）约占34MB，通常保持默认值即可。",
        }
    }

    pub fn settings_tab_translate(self) -> &'static str {
        match self {
            Lang::Japanese => "翻訳機能",
            Lang::English  => "Translate",
            Lang::Chinese  => "翻译功能",
        }
    }

    pub fn settings_tab_explorer(self) -> &'static str {
        match self {
            Lang::Japanese => "エクスプローラー",
            Lang::English  => "Explorer",
            Lang::Chinese  => "资源管理器",
        }
    }

    pub fn settings_card_date_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "サムネカードの日付表示",
            Lang::English  => "Thumbnail card date",
            Lang::Chinese  => "缩略图卡片的日期显示",
        }
    }

    pub fn settings_card_date_mode_label(self) -> &'static str {
        match self {
            Lang::Japanese => "モード",
            Lang::English  => "Mode",
            Lang::Chinese  => "模式",
        }
    }

    pub fn settings_card_date_mode_auto(self) -> &'static str {
        match self {
            Lang::Japanese => "自動（表示言語に従う）",
            Lang::English  => "Auto (follow UI language)",
            Lang::Chinese  => "自动（跟随界面语言）",
        }
    }

    pub fn settings_card_date_mode_sort(self) -> &'static str {
        match self {
            Lang::Japanese => "ソート基準（20260131）",
            Lang::English  => "Sort-friendly (20260131)",
            Lang::Chinese  => "排序优先（20260131）",
        }
    }

    pub fn settings_card_date_mode_custom(self) -> &'static str {
        match self {
            Lang::Japanese => "カスタム",
            Lang::English  => "Custom",
            Lang::Chinese  => "自定义",
        }
    }

    pub fn settings_card_date_auto_style_label(self) -> &'static str {
        match self {
            Lang::Japanese => "自動時の書式",
            Lang::English  => "Auto format",
            Lang::Chinese  => "自动模式的格式",
        }
    }

    pub fn settings_card_date_order_label(self) -> &'static str {
        match self {
            Lang::Japanese => "表示順",
            Lang::English  => "Order",
            Lang::Chinese  => "顺序",
        }
    }

    pub fn settings_card_date_sep_label(self) -> &'static str {
        match self {
            Lang::Japanese => "区切り文字",
            Lang::English  => "Separator",
            Lang::Chinese  => "分隔符",
        }
    }

    pub fn settings_card_date_year_label(self) -> &'static str {
        match self {
            Lang::Japanese => "年の桁",
            Lang::English  => "Year digits",
            Lang::Chinese  => "年份位数",
        }
    }

    pub fn settings_card_date_month_label(self) -> &'static str {
        match self {
            Lang::Japanese => "月の表記",
            Lang::English  => "Month style",
            Lang::Chinese  => "月份表示",
        }
    }

    pub fn settings_card_date_sep_none(self) -> &'static str {
        match self {
            Lang::Japanese => "なし",
            Lang::English  => "None",
            Lang::Chinese  => "无",
        }
    }

    pub fn settings_card_date_preview(self, example: &str) -> String {
        match self {
            Lang::Japanese => format!("例: {example}"),
            Lang::English  => format!("Example: {example}"),
            Lang::Chinese  => format!("示例：{example}"),
        }
    }

    pub fn settings_translate_experimental_note(self) -> &'static str {
        match self {
            Lang::Japanese => "実験的機能: ローカルAI(Ollama/OpenWebUI等のOpenAI互換API)を利用したOCRテキスト抽出です。クラウドAPIは未対応です。",
            Lang::English  => "Experimental: OCR text extraction via a local AI (Ollama/OpenWebUI-style OpenAI-compatible API). Cloud APIs are not supported.",
            Lang::Chinese  => "实验性功能：通过本地AI(Ollama/OpenWebUI等OpenAI兼容API)进行OCR文本提取。暂不支持云端API。",
        }
    }

    pub fn settings_translate_url_label(self) -> &'static str {
        match self {
            Lang::Japanese => "APIベースURL",
            Lang::English  => "API base URL",
            Lang::Chinese  => "API基础URL",
        }
    }

    /// 翻訳モデル選択(主)。OCRモデルは既定でこの値に追従する。
    pub fn settings_translate_translation_model_label(self) -> &'static str {
        match self {
            Lang::Japanese => "翻訳モデル",
            Lang::English  => "Translation model",
            Lang::Chinese  => "翻译模型",
        }
    }

    /// OCRモデル選択。未変更なら翻訳モデルに追従し、選ぶと以後は独立する。
    pub fn settings_translate_ocr_model_label(self) -> &'static str {
        match self {
            Lang::Japanese => "OCRモデル",
            Lang::English  => "OCR model",
            Lang::Chinese  => "OCR模型",
        }
    }

    pub fn settings_translate_model_unselected(self) -> &'static str {
        match self {
            Lang::Japanese => "(未選択)",
            Lang::English  => "(none selected)",
            Lang::Chinese  => "(未选择)",
        }
    }

    pub fn settings_translate_no_models_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "先に「モデル取得」を実行してください",
            Lang::English  => "Fetch the model list first",
            Lang::Chinese  => "请先执行「获取模型」",
        }
    }

    /// モデル一覧が未取得(ダイアログ限定の一時状態、開き直すたびに空になる)でも、
    /// 保存済みの選択値自体は消えていないことを示す表示。「設定が消えた」ように
    /// 見せないための保険（実際の値はtranslate_cfgに残ったまま）。
    pub fn settings_translate_current_model_label(self, model: &str) -> String {
        match self {
            Lang::Japanese => format!("現在の設定: {model}"),
            Lang::English  => format!("Current: {model}"),
            Lang::Chinese  => format!("当前设置: {model}"),
        }
    }

    pub fn settings_translate_test_button(self) -> &'static str {
        match self {
            Lang::Japanese => "モデル取得",
            Lang::English  => "Fetch models",
            Lang::Chinese  => "获取模型",
        }
    }

    pub fn settings_translate_testing(self) -> &'static str {
        match self {
            Lang::Japanese => "確認中…",
            Lang::English  => "Checking…",
            Lang::Chinese  => "确认中…",
        }
    }

    pub fn settings_translate_overlay_width_label(self) -> &'static str {
        match self {
            Lang::Japanese => "オーバーレイ横幅",
            Lang::English  => "Overlay width",
            Lang::Chinese  => "浮层宽度",
        }
    }

    pub fn translate_overlay_open_folder_button(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダを開く",
            Lang::English  => "Open folder",
            Lang::Chinese  => "打开文件夹",
        }
    }

    /// 子ウィンドウ左ペインの見出し(OCR原文)。
    pub fn translate_child_ocr_pane_title(self) -> &'static str {
        match self {
            Lang::Japanese => "OCR原文",
            Lang::English  => "OCR text",
            Lang::Chinese  => "OCR原文",
        }
    }

    /// 子ウィンドウ右ペインの見出し(翻訳結果)。
    pub fn translate_child_translation_pane_title(self) -> &'static str {
        match self {
            Lang::Japanese => "翻訳結果",
            Lang::English  => "Translation",
            Lang::Chinese  => "翻译结果",
        }
    }

    /// 子ウィンドウの[取得]ボタン(1P単位でOCRを実行)。
    pub fn translate_child_retry_button(self) -> &'static str {
        match self {
            Lang::Japanese => "取得",
            Lang::English  => "OCR",
            Lang::Chinese  => "识别",
        }
    }

    /// 子ウィンドウの[翻訳]ボタン。
    pub fn translate_child_retranslate_button(self) -> &'static str {
        match self {
            Lang::Japanese => "翻訳",
            Lang::English  => "Translate",
            Lang::Chinese  => "翻译",
        }
    }

    /// 子ウィンドウの最前面固定トグル。
    pub fn translate_child_always_on_top_toggle(self) -> &'static str {
        match self {
            Lang::Japanese => "最前面固定",
            Lang::English  => "Always on top",
            Lang::Chinese  => "始终置顶",
        }
    }

    /// 翻訳実行の絶対条件(OCR txt取得済み)を満たさない場合のフォールバックメッセージ。
    /// OCRと翻訳は完全に独立したボタン/処理であり、E2Eで自動連鎖はしない。
    pub fn translate_child_ocr_required(self) -> &'static str {
        match self {
            Lang::Japanese => "OCRを取得してから実行してください",
            Lang::English  => "Run OCR first before translating",
            Lang::Chinese  => "请先执行OCR后再翻译",
        }
    }

    /// 翻訳機能の言語ドロップダウン（原文/翻訳先共通）の表示名。
    pub fn translate_lang_label(self, lang: crate::translate::TranslateLang) -> &'static str {
        use crate::translate::TranslateLang;
        match (self, lang) {
            (Lang::Japanese, TranslateLang::Japanese)         => "日本語",
            (Lang::Japanese, TranslateLang::ChineseSimplified)  => "中国語(簡体字)",
            (Lang::Japanese, TranslateLang::ChineseTraditional) => "中国語(繁体字)",
            (Lang::Japanese, TranslateLang::English)            => "英語",
            (Lang::Japanese, TranslateLang::Korean)             => "韓国語",
            (Lang::English, TranslateLang::Japanese)          => "Japanese",
            (Lang::English, TranslateLang::ChineseSimplified)  => "Chinese (Simplified)",
            (Lang::English, TranslateLang::ChineseTraditional) => "Chinese (Traditional)",
            (Lang::English, TranslateLang::English)            => "English",
            (Lang::English, TranslateLang::Korean)             => "Korean",
            (Lang::Chinese, TranslateLang::Japanese)          => "日语",
            (Lang::Chinese, TranslateLang::ChineseSimplified)  => "简体中文",
            (Lang::Chinese, TranslateLang::ChineseTraditional) => "繁体中文",
            (Lang::Chinese, TranslateLang::English)            => "英语",
            (Lang::Chinese, TranslateLang::Korean)             => "韩语",
        }
    }

    /// 言語ドロップダウンが未設定状態のときの表示名。
    pub fn translate_lang_unset_label(self) -> &'static str {
        match self {
            Lang::Japanese => "未設定",
            Lang::English  => "Not set",
            Lang::Chinese  => "未设置",
        }
    }

    /// 原文/翻訳先言語のどちらかが未設定のまま翻訳を実行しようとした場合のエラー。
    pub fn translate_child_lang_required(self) -> &'static str {
        match self {
            Lang::Japanese => "原文言語と翻訳先言語を設定してください",
            Lang::English  => "Please set both the source and target languages",
            Lang::Chinese  => "请设置原文语言和翻译目标语言",
        }
    }

    /// 保存済み翻訳データの言語ペアと、現在UIで選択中の言語ペアが食い違っている場合の警告。
    /// `saved`には「原文→翻訳先」形式でラベル済みの文字列を渡す。
    pub fn translate_child_lang_mismatch_notice(self, saved: &str) -> String {
        match self {
            Lang::Japanese => format!("保存済みデータの言語: {saved}（現在の選択と異なります）"),
            Lang::English  => format!("Saved data language: {saved} (differs from current selection)"),
            Lang::Chinese  => format!("已保存数据的语言: {saved}（与当前选择不同）"),
        }
    }

    /// 子ウィンドウの[言語判定]ボタン。OCR原文を翻訳モデルへ渡して原文言語を推測する。
    pub fn translate_child_lang_detect_button(self) -> &'static str {
        match self {
            Lang::Japanese => "言語判定",
            Lang::English  => "Detect language",
            Lang::Chinese  => "语言判定",
        }
    }

    /// 言語判定結果が現在の原文/翻訳先設定と食い違う場合の確認メッセージ。
    pub fn translate_lang_detect_conflict_notice(self, detected: &str) -> String {
        match self {
            Lang::Japanese => format!("判定結果: {detected}（現在の設定と異なります）"),
            Lang::English  => format!("Detected: {detected} (differs from current setting)"),
            Lang::Chinese  => format!("判定结果: {detected}（与当前设置不同）"),
        }
    }

    /// 上記確認の[判定結果を設定]ボタン。
    pub fn translate_lang_detect_apply_button(self) -> &'static str {
        match self {
            Lang::Japanese => "判定結果を設定",
            Lang::English  => "Apply detected",
            Lang::Chinese  => "应用判定结果",
        }
    }

    /// 上記確認の[現在の設定を維持]ボタン。
    pub fn translate_lang_detect_keep_button(self) -> &'static str {
        match self {
            Lang::Japanese => "現在の設定を維持",
            Lang::English  => "Keep current setting",
            Lang::Chinese  => "保留当前设置",
        }
    }

    pub fn translate_overlay_running(self) -> &'static str {
        match self {
            Lang::Japanese => "解析中…（モデル未ロード時は数十秒以上かかることがあります）",
            Lang::English  => "Analyzing… (can take a while on first run if the model needs to load)",
            Lang::Chinese  => "分析中…（模型首次加载时可能需要较长时间）",
        }
    }

    pub fn translate_overlay_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "(未実行)",
            Lang::English  => "(not run yet)",
            Lang::Chinese  => "(尚未运行)",
        }
    }

    pub fn translate_overlay_failed_prefix(self) -> &'static str {
        match self {
            Lang::Japanese => "失敗",
            Lang::English  => "Failed",
            Lang::Chinese  => "失败",
        }
    }

    pub fn translate_overlay_fallback_notice(self) -> &'static str {
        match self {
            Lang::Japanese => "形式解析に失敗、簡易表示です",
            Lang::English  => "Structured parse failed; showing raw fallback",
            Lang::Chinese  => "结构化解析失败，显示为简易结果",
        }
    }

    pub fn translate_overlay_model_missing(self) -> &'static str {
        match self {
            Lang::Japanese => "モデル名が未設定です",
            Lang::English  => "Model name is not set",
            Lang::Chinese  => "尚未设置模型名称",
        }
    }

    pub fn translate_overlay_no_page(self) -> &'static str {
        match self {
            Lang::Japanese => "ページ画像を取得できませんでした",
            Lang::English  => "Could not read the current page image",
            Lang::Chinese  => "无法获取当前页面图像",
        }
    }

    pub fn settings_image_filter_reset_button(self) -> &'static str {
        match self {
            Lang::Japanese => "既定値に戻す",
            Lang::English  => "Reset",
            Lang::Chinese  => "恢复默认",
        }
    }

    pub fn settings_image_filter_instant_save_notice(self) -> &'static str {
        match self {
            Lang::Japanese => "このタブの変更は即時セーブされます",
            Lang::English  => "Changes in this tab are saved instantly",
            Lang::Chinese  => "此标签页的更改会即时保存",
        }
    }

    pub fn settings_image_filter_color_section_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 色系統フィルター",
            Lang::English  => "■ Color filter",
            Lang::Chinese  => "■ 色彩滤镜",
        }
    }

    pub fn settings_image_filter_color_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "同時に有効化できるのは1つのみです。ビューアーの静止画表示にのみ効き、アニメーション再生やサムネイルには影響しません。",
            Lang::English  => "Only one can be active at a time. Affects the viewer's still-image display only — not animation playback or thumbnails.",
            Lang::Chinese  => "同一时间只能启用一种。仅影响查看器的静止图像显示，不影响动画播放或缩略图。",
        }
    }

    pub fn settings_image_filter_mode_none(self) -> &'static str {
        match self {
            Lang::Japanese => "なし",
            Lang::English  => "None",
            Lang::Chinese  => "无",
        }
    }

    pub fn settings_image_filter_mode_blue_light_cut(self) -> &'static str {
        match self {
            Lang::Japanese => "ブルーライトカット",
            Lang::English  => "Blue light cut",
            Lang::Chinese  => "蓝光过滤",
        }
    }

    pub fn settings_image_filter_mode_sepia(self) -> &'static str {
        match self {
            Lang::Japanese => "セピア",
            Lang::English  => "Sepia",
            Lang::Chinese  => "怀旧棕褐",
        }
    }

    pub fn settings_image_filter_mode_grayscale(self) -> &'static str {
        match self {
            Lang::Japanese => "モノクロ",
            Lang::English  => "Grayscale",
            Lang::Chinese  => "黑白",
        }
    }

    pub fn settings_image_filter_blc_temp_label(self) -> &'static str {
        match self {
            Lang::Japanese => "色温度",
            Lang::English  => "Color temperature",
            Lang::Chinese  => "色温",
        }
    }

    pub fn settings_image_filter_blc_temp_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "プリセットボタンとスライダーは同じ値を書き換えます。最後に操作した方が有効値になります。",
            Lang::English  => "Preset buttons and the slider write the same value — whichever you touch last takes effect.",
            Lang::Chinese  => "预设按钮与滑块共用同一个值，以最后操作的为准。",
        }
    }

    pub fn settings_image_filter_tone_section_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ トーン調整",
            Lang::English  => "■ Tone adjustments",
            Lang::Chinese  => "■ 色调调整",
        }
    }

    pub fn settings_image_filter_tone_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "色系統フィルターとは独立して、常に重ねがけできます。",
            Lang::English  => "These stack independently of the color filter above and can always be combined.",
            Lang::Chinese  => "与上方色彩滤镜相互独立，随时可叠加使用。",
        }
    }

    pub fn settings_image_filter_gamma_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ガンマ",
            Lang::English  => "Gamma",
            Lang::Chinese  => "伽马",
        }
    }

    pub fn settings_image_filter_brightness_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ブライトネス",
            Lang::English  => "Brightness",
            Lang::Chinese  => "亮度",
        }
    }

    pub fn settings_image_filter_sharpness_label(self) -> &'static str {
        match self {
            Lang::Japanese => "シャープネス",
            Lang::English  => "Sharpness",
            Lang::Chinese  => "锐化",
        }
    }

    pub fn settings_image_filter_order_section_label(self) -> &'static str {
        match self {
            Lang::Japanese => "■ 処理順",
            Lang::English  => "■ Processing order",
            Lang::Chinese  => "■ 处理顺序",
        }
    }

    pub fn settings_image_filter_order_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "カードをドラッグして並べ替えます。上から順に適用されます。",
            Lang::English  => "Drag the cards to reorder. Applied from top to bottom.",
            Lang::Chinese  => "拖动卡片调整顺序，按从上到下的顺序应用。",
        }
    }

    pub fn settings_image_filter_stage_color_label(self) -> &'static str {
        match self {
            Lang::Japanese => "色系統フィルター",
            Lang::English  => "Color filter",
            Lang::Chinese  => "色彩滤镜",
        }
    }

    pub fn blue_light_cut_toggle_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ブルーライトカット",
            Lang::English  => "Blue light cut",
            Lang::Chinese  => "蓝光过滤",
        }
    }

    pub fn settings_version_label(self) -> &'static str {
        match self {
            Lang::Japanese => "バージョン",
            Lang::English  => "Version",
            Lang::Chinese  => "版本",
        }
    }

    pub fn settings_startup_use_last_dir(self) -> &'static str {
        match self {
            Lang::Japanese => "アプリ終了時に居たフォルダへ復帰する",
            Lang::English  => "Restore the folder open at exit on next launch",
            Lang::Chinese  => "启动时恢复上次退出时所在的文件夹",
        }
    }

    pub fn settings_startup_use_last_dir_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "アクセスできない場合（ネットワークドライブ切断など）は下の固定フォルダへフォールバックします。",
            Lang::English  => "Falls back to the fixed folder below if it's no longer accessible (e.g. a disconnected network drive).",
            Lang::Chinese  => "若无法访问（如网络驱动器断开），将回退到下方的固定文件夹。",
        }
    }

    pub fn settings_startup_fixed_dir_label(self) -> &'static str {
        match self {
            Lang::Japanese => "起動時に開く固定フォルダ",
            Lang::English  => "Fixed folder to open at startup",
            Lang::Chinese  => "启动时打开的固定文件夹",
        }
    }

    pub fn settings_startup_fixed_dir_explain(self) -> &'static str {
        match self {
            Lang::Japanese => "空欄ならホームディレクトリ、ホームにも移動できなければルートを使います。",
            Lang::English  => "Leave empty to use the home directory, or the root if that's unavailable too.",
            Lang::Chinese  => "留空则使用主目录，若主目录也无法使用则使用根目录。",
        }
    }

    pub fn settings_viewer_blocked(self) -> &'static str {
        match self {
            Lang::Japanese => "設定変更中は操作できません",
            Lang::English  => "Locked while settings are open",
            Lang::Chinese  => "设置窗口打开期间无法操作",
        }
    }

    // ── ツールパレット（ビューアー内オーバーレイの5x2グリッド） ──────────────

    pub fn tool_palette_toggle_label_blue_light_cut(self) -> &'static str {
        match self {
            Lang::Japanese => "ブルーライトカット",
            Lang::English  => "Blue Light Cut",
            Lang::Chinese  => "蓝光过滤",
        }
    }

    pub fn tool_palette_toggle_label_gamma(self) -> &'static str {
        match self {
            Lang::Japanese => "ガンマ有効",
            Lang::English  => "Gamma",
            Lang::Chinese  => "伽马校正",
        }
    }

    pub fn tool_palette_toggle_label_brightness(self) -> &'static str {
        match self {
            Lang::Japanese => "ブライトネス有効",
            Lang::English  => "Brightness",
            Lang::Chinese  => "亮度调整",
        }
    }

    pub fn tool_palette_toggle_label_sharpness(self) -> &'static str {
        match self {
            Lang::Japanese => "シャープネス有効",
            Lang::English  => "Sharpness",
            Lang::Chinese  => "锐化开启",
        }
    }

    pub fn tool_palette_toggle_label_magnifier(self) -> &'static str {
        match self {
            Lang::Japanese => "虫眼鏡",
            Lang::English  => "Magnifier",
            Lang::Chinese  => "放大镜",
        }
    }

    pub fn tool_palette_toggle_label_image_info(self) -> &'static str {
        match self {
            Lang::Japanese => "画像情報表示",
            Lang::English  => "Image info",
            Lang::Chinese  => "显示图像信息",
        }
    }

    /// 右下の画像情報で、ウィンドウ追従（フィット）表示中に解像度の先頭へ付ける短い印。
    pub fn image_info_mode_fit(self) -> &'static str {
        match self {
            Lang::Japanese => "追従",
            Lang::English  => "Fit",
            Lang::Chinese  => "适应",
        }
    }

    /// 右下の画像情報で、原寸表示中に解像度の先頭へ付ける短い印。
    pub fn image_info_mode_actual(self) -> &'static str {
        match self {
            Lang::Japanese => "原寸",
            Lang::English  => "1:1",
            Lang::Chinese  => "原尺寸",
        }
    }

    pub fn tool_palette_toggle_label_koma_mode(self) -> &'static str {
        match self {
            Lang::Japanese => "コマ送りモード",
            Lang::English  => "Panel mode",
            Lang::Chinese  => "分镜模式",
        }
    }

    pub fn tool_palette_toggle_label_fit_width(self) -> &'static str {
        match self {
            Lang::Japanese => "幅フィット",
            Lang::English  => "Fit width",
            Lang::Chinese  => "适应宽度",
        }
    }

    pub fn tool_palette_toggle_label_fit_height(self) -> &'static str {
        match self {
            Lang::Japanese => "高さフィット",
            Lang::English  => "Fit height",
            Lang::Chinese  => "适应高度",
        }
    }

    /// ツールバーのフィット基準軸ボタンの表示（現在の基準軸）。
    pub fn toolbar_fit_mode_contain(self) -> &'static str {
        match self {
            Lang::Japanese => "全体",
            Lang::English  => "Fit all",
            Lang::Chinese  => "全部",
        }
    }

    pub fn toolbar_fit_mode_width(self) -> &'static str {
        match self {
            Lang::Japanese => "幅",
            Lang::English  => "Width",
            Lang::Chinese  => "宽度",
        }
    }

    pub fn toolbar_fit_mode_height(self) -> &'static str {
        match self {
            Lang::Japanese => "高さ",
            Lang::English  => "Height",
            Lang::Chinese  => "高度",
        }
    }

    pub fn toolbar_fit_mode_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "フィットの基準を切り替え（全体 → 幅 → 高さ）\n幅/高さのときは、はみ出す側をドラッグでスクロールです。書庫を切り替えると全体に戻る",
            Lang::English  => "Cycle the fit basis (all → width → height)\nIn width/height, drag to scroll the overflowing side. Resets to all when the archive changes",
            Lang::Chinese  => "切换适应基准（全部 → 宽度 → 高度）\n宽度/高度时，拖动以滚动溢出的一侧。切换压缩包时恢复为全部",
        }
    }

    /// ツールバーのホイール動作ボタンの表示（現在の動作）。
    pub fn toolbar_wheel_mode_zoom(self) -> &'static str {
        match self {
            Lang::Japanese => "拡大",
            Lang::English  => "Zoom",
            Lang::Chinese  => "缩放",
        }
    }

    pub fn toolbar_wheel_mode_scroll(self) -> &'static str {
        match self {
            Lang::Japanese => "スクロール",
            Lang::English  => "Scroll",
            Lang::Chinese  => "滚动",
        }
    }

    pub fn toolbar_wheel_mode_tip(self, enabled: bool) -> &'static str {
        match (self, enabled) {
            (Lang::Japanese, true) => "ホイールの動作を切り替え（拡大 ⇔ スクロール）\nスクロール中も拡大はShift+ホイールです。端に着いてもページは送られない",
            (Lang::English,  true) => "Switch the wheel action (zoom ⇔ scroll)\nWhile scrolling, Shift+wheel still zooms. The page does not turn at the edge",
            (Lang::Chinese,  true) => "切换滚轮动作（缩放 ⇔ 滚动）\n滚动时仍可用Shift+滚轮缩放。到达边缘不会翻页",
            (Lang::Japanese, false) => "ホイールの動作切り替え（幅/高さフィット中のみ使えます）",
            (Lang::English,  false) => "Wheel action switch (available only in fit-width/height)",
            (Lang::Chinese,  false) => "滚轮动作切换（仅在适应宽度/高度时可用）",
        }
    }

    pub fn decode_edge_prompt_title(self) -> &'static str {
        match self {
            Lang::Japanese => "既定値の更新",
            Lang::English  => "Default value updated",
            Lang::Chinese  => "默认值已更新",
        }
    }

    /// 原寸時の最大長辺幅の既定値底上げの確認ダイアログの本文。`current` は保存済みの値(px)。
    pub fn decode_edge_prompt_body(self, current: u32, new_default: u32) -> String {
        match self {
            Lang::Japanese => format!(
                "既定値が更新されました。\n現在の設定値が既定値より下回るので新既定値({new_default})に更新しますか？\n\n原寸時に許容する最大長辺幅: 現在 {current} px → {new_default} px"
            ),
            Lang::English => format!(
                "The default value has been updated.\nYour current setting is below the new default ({new_default}). Update it to the new default?\n\nMax long edge for original size: {current} px -> {new_default} px"
            ),
            Lang::Chinese => format!(
                "默认值已更新。\n当前设置低于新的默认值（{new_default}），是否更新为新的默认值？\n\n原始尺寸下允许的最大长边：当前 {current} px → {new_default} px"
            ),
        }
    }

    pub fn decode_edge_prompt_yes(self) -> &'static str {
        match self {
            Lang::Japanese => "はい",
            Lang::English  => "Yes",
            Lang::Chinese  => "是",
        }
    }

    pub fn decode_edge_prompt_no(self) -> &'static str {
        match self {
            Lang::Japanese => "いいえ",
            Lang::English  => "No",
            Lang::Chinese  => "否",
        }
    }

    pub fn magnifier_zoom_notice_title(self) -> &'static str {
        match self {
            Lang::Japanese => "キー割り当ての更新",
            Lang::English  => "Key assignment updated",
            Lang::Chinese  => "按键分配已更新",
        }
    }

    /// 虫眼鏡の拡大縮小の割り当て結果の本文（起動時のOKダイアログ）。
    pub fn magnifier_zoom_notice_body(self, notice: &crate::keymap::MagnifierZoomNotice) -> String {
        use crate::keymap::WheelModifier as M;
        let name = |m: M| match m {
            M::Shift => "SHIFT",
            M::Ctrl => "CTRL",
            M::ShiftCtrl => "SHIFT+CTRL",
        };
        let Some(assigned) = notice.assigned else {
            return match self {
                Lang::Japanese => "画像の拡大縮小の既定動作を割り当てられませんでした。\nSHIFT / CTRL / SHIFT+CTRL のマウスホイールがすべて他の操作に使われています。\n設定のキーアサインから割り当ててください。".to_string(),
                Lang::English  => "Could not assign the default zoom action.\nMouse wheel with SHIFT / CTRL / SHIFT+CTRL is already used by other actions.\nPlease assign it in the key assignment settings.".to_string(),
                Lang::Chinese  => "无法分配图像缩放的默认操作。\nSHIFT / CTRL / SHIFT+CTRL 加鼠标滚轮均已被其他操作占用。\n请在按键分配设置中进行分配。".to_string(),
            };
        };
        let n = name(assigned);
        let mut text = match self {
            Lang::Japanese => format!("{n}+マウスホイールが画像の拡大縮小の既定動作として登録されました。"),
            Lang::English  => format!("{n}+mouse wheel is now registered as the default action for zooming images."),
            Lang::Chinese  => format!("{n}+鼠标滚轮已注册为图像缩放的默认操作。"),
        };
        if assigned != M::Shift {
            text.push_str(match self {
                Lang::Japanese => "\n（SHIFT+マウスホイールは既に他の操作に割り当てられていたため）",
                Lang::English  => "\n(SHIFT+mouse wheel was already assigned to another action.)",
                Lang::Chinese  => "\n（SHIFT+鼠标滚轮已被其他操作占用。）",
            });
        }
        if notice.file_nav_moved {
            text.push_str(match self {
                Lang::Japanese => "\nこれまで SHIFT+マウスホイール だった「前後のファイルへ移動（副）」は CTRL+マウスホイール に変更されました。",
                Lang::English  => "\n\"Previous/next file (secondary)\", previously on SHIFT+mouse wheel, is now on CTRL+mouse wheel.",
                Lang::Chinese  => "\n原先的 SHIFT+鼠标滚轮“上一个/下一个文件（副）”已改为 CTRL+鼠标滚轮。",
            });
        }
        text
    }

    /// 虫眼鏡バーの詳細／簡易ボタンのラベル（現在の状態を表示する）。
    pub fn magnifier_detail_button_label(self, detail: bool) -> &'static str {
        match (self, detail) {
            (Lang::Japanese, true)  => "詳細",
            (Lang::Japanese, false) => "簡易",
            (Lang::English,  true)  => "Detail",
            (Lang::English,  false) => "Simple",
            (Lang::Chinese,  true)  => "详细",
            (Lang::Chinese,  false) => "简易",
        }
    }

    /// モード終了ボタンのラベル。
    pub fn magnifier_exit_button_label(self) -> &'static str {
        match self {
            Lang::Japanese => "モード終了",
            Lang::English  => "Exit",
            Lang::Chinese  => "退出",
        }
    }

    pub fn magnifier_exit_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "虫眼鏡モードを終了する",
            Lang::English  => "Leave the magnifier mode",
            Lang::Chinese  => "退出放大镜模式",
        }
    }

    pub fn magnifier_notch_step_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "1ノッチの倍率（クリックで切替）",
            Lang::English  => "Zoom per wheel notch (click to change)",
            Lang::Chinese  => "每格滚轮的缩放倍率（点击切换）",
        }
    }

    pub fn magnifier_detail_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "スライダーの目盛り：詳細／簡易（クリックで切替）",
            Lang::English  => "Slider ticks: detailed / simple (click to toggle)",
            Lang::Chinese  => "滑块刻度：详细／简易（点击切换）",
        }
    }

    pub fn tool_palette_action_label_next_page(self) -> &'static str {
        match self {
            Lang::Japanese => "次のページ",
            Lang::English  => "Next Page",
            Lang::Chinese  => "下一页",
        }
    }

    pub fn tool_palette_action_label_prev_page(self) -> &'static str {
        match self {
            Lang::Japanese => "前のページ",
            Lang::English  => "Prev Page",
            Lang::Chinese  => "上一页",
        }
    }

    pub fn tool_palette_action_label_open_folder(self) -> &'static str {
        match self {
            Lang::Japanese => "フォルダを開く",
            Lang::English  => "Open Folder",
            Lang::Chinese  => "打开文件夹",
        }
    }

    pub fn tool_palette_action_label_toggle_fullscreen(self) -> &'static str {
        match self {
            Lang::Japanese => "最大化",
            Lang::English  => "Maximize",
            Lang::Chinese  => "最大化",
        }
    }

    pub fn tool_palette_action_label_slideshow_toggle(self) -> &'static str {
        match self {
            Lang::Japanese => "スライドショー",
            Lang::English  => "Slideshow",
            Lang::Chinese  => "幻灯片放映",
        }
    }

    pub fn tool_palette_action_label_koma_next(self) -> &'static str {
        match self {
            Lang::Japanese => "コマ送り",
            Lang::English  => "Next Panel",
            Lang::Chinese  => "下一格",
        }
    }

    pub fn tool_palette_action_label_koma_prev(self) -> &'static str {
        match self {
            Lang::Japanese => "コマ戻し",
            Lang::English  => "Prev Panel",
            Lang::Chinese  => "上一格",
        }
    }

    pub fn tool_palette_action_label_file_nav_prev(self) -> &'static str {
        match self {
            Lang::Japanese => "前のファイル",
            Lang::English  => "Prev File",
            Lang::Chinese  => "上一个文件",
        }
    }

    pub fn tool_palette_action_label_file_nav_next(self) -> &'static str {
        match self {
            Lang::Japanese => "次のファイル",
            Lang::English  => "Next File",
            Lang::Chinese  => "下一个文件",
        }
    }

    pub fn tool_palette_action_label_jump_first_page(self) -> &'static str {
        match self {
            Lang::Japanese => "先頭ページへ",
            Lang::English  => "Jump to First Page",
            Lang::Chinese  => "跳到首页",
        }
    }

    pub fn tool_palette_action_label_jump_last_page(self) -> &'static str {
        match self {
            Lang::Japanese => "末尾ページへ",
            Lang::English  => "Jump to Last Page",
            Lang::Chinese  => "跳到末页",
        }
    }

    pub fn tool_palette_action_label_toggle_zoom_actual(self) -> &'static str {
        match self {
            Lang::Japanese => "等倍/fit切替",
            Lang::English  => "Toggle Actual Size",
            Lang::Chinese  => "切换等倍/适应",
        }
    }

    pub fn tool_palette_action_label_cycle_page_mode(self) -> &'static str {
        match self {
            Lang::Japanese => "ページモード切替",
            Lang::English  => "Cycle Page Mode",
            Lang::Chinese  => "切换页面模式",
        }
    }

    pub fn tool_palette_action_label_cycle_spread_offset(self) -> &'static str {
        match self {
            Lang::Japanese => "見開きオフセット切替",
            Lang::English  => "Cycle Spread Offset",
            Lang::Chinese  => "切换跨页偏移",
        }
    }

    pub fn tool_palette_action_label_apply_slot1(self) -> &'static str {
        match self {
            Lang::Japanese => "スロット1適用",
            Lang::English  => "Apply Slot 1",
            Lang::Chinese  => "应用插槽1",
        }
    }

    pub fn tool_palette_action_label_apply_slot2(self) -> &'static str {
        match self {
            Lang::Japanese => "スロット2適用",
            Lang::English  => "Apply Slot 2",
            Lang::Chinese  => "应用插槽2",
        }
    }

    pub fn tool_palette_action_label_apply_slot3(self) -> &'static str {
        match self {
            Lang::Japanese => "スロット3適用",
            Lang::English  => "Apply Slot 3",
            Lang::Chinese  => "应用插槽3",
        }
    }

    pub fn tool_palette_action_label_apply_slot4(self) -> &'static str {
        match self {
            Lang::Japanese => "スロット4適用",
            Lang::English  => "Apply Slot 4",
            Lang::Chinese  => "应用插槽4",
        }
    }

    pub fn tool_palette_action_label_cycle_apply_slot(self) -> &'static str {
        match self {
            Lang::Japanese => "スロット適用切替",
            Lang::English  => "Cycle Apply Slot",
            Lang::Chinese  => "切换应用插槽",
        }
    }

    pub fn tool_palette_action_label_cycle_thumbbar(self) -> &'static str {
        match self {
            Lang::Japanese => "サムネバー切替",
            Lang::English  => "Cycle Thumbnail Bar",
            Lang::Chinese  => "切换缩略图栏",
        }
    }

    /// サムネバー切替ボタンのマス内に出す現在状態の文字（配置の4方向、または非表示）。
    pub fn tool_palette_thumbbar_state(self, pos: crate::gui_config::ThumbbarPos) -> &'static str {
        use crate::gui_config::ThumbbarPos;
        match (self, pos) {
            (Lang::English, ThumbbarPos::Top) => "TOP",
            (Lang::English, ThumbbarPos::Bottom) => "BOTTOM",
            (Lang::English, ThumbbarPos::Left) => "LEFT",
            (Lang::English, ThumbbarPos::Right) => "RIGHT",
            (_, ThumbbarPos::Top) => "上",
            (_, ThumbbarPos::Bottom) => "下",
            (_, ThumbbarPos::Left) => "左",
            (_, ThumbbarPos::Right) => "右",
            (Lang::Chinese, ThumbbarPos::None) => "关闭",
            (_, ThumbbarPos::None) => "OFF",
        }
    }

    // ── ツールパレット登録メニューのカテゴリ（tool_palette/category.rs） ──

    pub fn tool_palette_category_navigate(self) -> &'static str {
        match self {
            Lang::Japanese => "ナビゲート",
            Lang::English  => "Navigate",
            Lang::Chinese  => "导航",
        }
    }

    pub fn tool_palette_category_reading_view(self) -> &'static str {
        match self {
            Lang::Japanese => "読書補助（閲覧）",
            Lang::English  => "Reading Aids (Viewing)",
            Lang::Chinese  => "阅读辅助（浏览）",
        }
    }

    pub fn tool_palette_category_image_quality(self) -> &'static str {
        match self {
            Lang::Japanese => "画質",
            Lang::English  => "Image Quality",
            Lang::Chinese  => "画质",
        }
    }

    pub fn tool_palette_category_display(self) -> &'static str {
        match self {
            Lang::Japanese => "表示・ウィンドウ",
            Lang::English  => "Display / Window",
            Lang::Chinese  => "显示・窗口",
        }
    }

    pub fn tool_palette_category_spread_settings(self) -> &'static str {
        match self {
            Lang::Japanese => "見開き設定",
            Lang::English  => "Spread Settings",
            Lang::Chinese  => "跨页设置",
        }
    }

    pub fn tool_palette_category_window_preset(self) -> &'static str {
        match self {
            Lang::Japanese => "ウィンドウプリセット",
            Lang::English  => "Window Preset",
            Lang::Chinese  => "窗口预设",
        }
    }

    pub fn tool_palette_dialog_title_image_filter(self) -> &'static str {
        match self {
            Lang::Japanese => "画像フィルタ",
            Lang::English  => "Image Filter",
            Lang::Chinese  => "图像滤镜",
        }
    }

    pub fn tool_palette_drag_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "ドラッグで移動",
            Lang::English  => "Drag to move",
            Lang::Chinese  => "拖动以移动",
        }
    }

    pub fn tool_palette_lock_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "位置の固定ON/OFF（ONの間はドラッグ移動できない）",
            Lang::English  => "Lock position ON/OFF (dragging disabled while ON)",
            Lang::Chinese  => "锁定位置开关（开启时无法拖动）",
        }
    }

    pub fn tool_palette_opacity_hint(self, pct: u8) -> String {
        match self {
            Lang::Japanese => format!("背景の透過度：{pct}%（クリックで10%刻みに変更）"),
            Lang::English  => format!("Background opacity: {pct}% (click to change by 10%)"),
            Lang::Chinese  => format!("背景透明度：{pct}%（点击以10%为单位调整）"),
        }
    }

    pub fn fs_close_button_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "閉じる (Esc)",
            Lang::English  => "Close (Esc)",
            Lang::Chinese  => "关闭 (Esc)",
        }
    }

    pub fn tool_palette_auto_hide_on_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "自動ハイドLOCK：ON（常時表示。クリックでOFFにするとポインタが外れて0.5秒後に自動的に隠れるようになります）",
            Lang::English  => "Auto-hide LOCK: ON (always shown. Click to turn OFF so it auto-hides 0.5s after the pointer leaves)",
            Lang::Chinese  => "自动隐藏锁定：开启（始终显示。点击关闭后，指针移出0.5秒将自动隐藏）",
        }
    }

    pub fn tool_palette_auto_hide_off_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "自動ハイドLOCK：OFF（ポインタが外れて0.5秒後に自動的に隠れます。クリックでONにすると常時表示に戻ります）",
            Lang::English  => "Auto-hide LOCK: OFF (auto-hides 0.5s after the pointer leaves. Click to turn ON to always show)",
            Lang::Chinese  => "自动隐藏锁定：关闭（指针移出0.5秒后自动隐藏。点击开启可始终显示）",
        }
    }

    pub fn tool_palette_size_hint(self, size_px: i32) -> String {
        match self {
            Lang::Japanese => format!("マスのサイズ：{size_px}px（クリックで段階変更）"),
            Lang::English  => format!("Slot size: {size_px}px (click to change)"),
            Lang::Chinese  => format!("格子尺寸：{size_px}px（点击切换）"),
        }
    }

    pub fn tool_palette_close_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "パレットを隠す（画面上で右クリックすると再表示）",
            Lang::English  => "Hide the palette (right-click the screen to show it again)",
            Lang::Chinese  => "隐藏工具面板（在画面上右键点击可重新显示）",
        }
    }

    pub fn tool_palette_row_edit_lock_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "行数編集ロックON/OFF（ONの間は下の−/＋ボタンが無効）",
            Lang::English  => "Row-edit lock ON/OFF (the −/+ buttons below are disabled while ON)",
            Lang::Chinese  => "行编辑锁定开关（开启时下方的−/+按钮不可用）",
        }
    }

    pub fn tool_palette_row_add_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "行を1つ増やす（最大5行。非表示だった行は元の内容のまま復活）",
            Lang::English  => "Add one row (up to 5 rows; a previously hidden row comes back with its content intact)",
            Lang::Chinese  => "增加一行（最多5行；之前隐藏的行会保留原内容恢复显示）",
        }
    }

    pub fn tool_palette_row_remove_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "行を1つ減らす（最小1行。内容は消さずに非表示にするだけ）",
            Lang::English  => "Remove one row (down to 1 row; this only hides it, content is kept)",
            Lang::Chinese  => "减少一行（最少1行；仅隐藏，内容不会被删除）",
        }
    }

    pub fn tool_palette_dialog_close(self) -> &'static str {
        match self {
            Lang::Japanese => "閉じる",
            Lang::English  => "Close",
            Lang::Chinese  => "关闭",
        }
    }

    pub fn tool_palette_slot_empty_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "空欄（右クリックで登録）",
            Lang::English  => "Empty (right-click to assign)",
            Lang::Chinese  => "空（右键点击以设置）",
        }
    }

    pub fn tool_palette_slot_change_suffix(self) -> &'static str {
        match self {
            Lang::Japanese => "（右クリックで変更）",
            Lang::English  => " (right-click to change)",
            Lang::Chinese  => "（右键点击以更改）",
        }
    }

    pub fn tool_palette_slot_hover_name_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ボタン名: ",
            Lang::English  => "Button: ",
            Lang::Chinese  => "按钮名称: ",
        }
    }

    pub fn tool_palette_slot_hover_shortcut_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ショートカットキー: ",
            Lang::English  => "Shortcut key: ",
            Lang::Chinese  => "快捷键: ",
        }
    }

    pub fn tool_palette_slot_hover_change_hint(self) -> &'static str {
        match self {
            Lang::Japanese => "(ボタン箇所を右クリックで各種変更)",
            Lang::English  => "(Right-click the button for various changes)",
            Lang::Chinese  => "（在按钮处右键点击进行各种更改）",
        }
    }

    pub fn tool_palette_slot_shortcut_none(self) -> &'static str {
        match self {
            Lang::Japanese => "なし",
            Lang::English  => "None",
            Lang::Chinese  => "无",
        }
    }

    pub fn tool_palette_key_assign_menu_label(self) -> &'static str {
        match self {
            Lang::Japanese => "キー割当",
            Lang::English  => "Assign key",
            Lang::Chinese  => "分配按键",
        }
    }

    pub fn tool_palette_key_assign_title(self) -> &'static str {
        match self {
            Lang::Japanese => "キー割当",
            Lang::English  => "Key assignment",
            Lang::Chinese  => "按键分配",
        }
    }

    pub fn tool_palette_key_assign_none(self) -> &'static str {
        match self {
            Lang::Japanese => "割当なし",
            Lang::English  => "Not assigned",
            Lang::Chinese  => "未分配",
        }
    }

    pub fn tool_palette_key_assign_prompt(self) -> &'static str {
        match self {
            Lang::Japanese => "割当をしたいキーを押してください",
            Lang::English  => "Press the key you want to assign",
            Lang::Chinese  => "请按下要分配的按键",
        }
    }

    pub fn tool_palette_key_assign_unassign(self) -> &'static str {
        match self {
            Lang::Japanese => "割当解除",
            Lang::English  => "Unassign",
            Lang::Chinese  => "解除分配",
        }
    }

    pub fn tool_palette_key_assign_save(self) -> &'static str {
        match self {
            Lang::Japanese => "保存",
            Lang::English  => "Save",
            Lang::Chinese  => "保存",
        }
    }

    pub fn tool_palette_key_assign_overwrite(self) -> &'static str {
        match self {
            Lang::Japanese => "上書き",
            Lang::English  => "Overwrite",
            Lang::Chinese  => "覆盖",
        }
    }

    pub fn tool_palette_key_assign_cancel(self) -> &'static str {
        match self {
            Lang::Japanese => "キャンセル",
            Lang::English  => "Cancel",
            Lang::Chinese  => "取消",
        }
    }

    pub fn tool_palette_key_assign_conflict(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("{name}機能とキー割当が衝突しています"),
            Lang::English  => format!("This key is already assigned to \"{name}\""),
            Lang::Chinese  => format!("该按键与“{name}”功能冲突"),
        }
    }

    pub fn tool_palette_key_assign_overwrite_note(self, name: &str) -> String {
        match self {
            Lang::Japanese => format!("この割当を優先して保存します。代わりに{name}機能の割当は削除されます"),
            Lang::English  => format!("This assignment will take priority. The key will be removed from \"{name}\""),
            Lang::Chinese  => format!("将优先保存此分配，“{name}”功能的按键分配将被删除"),
        }
    }

    pub fn tool_palette_rename_menu_label(self) -> &'static str {
        match self {
            Lang::Japanese => "ボタン名称の変更",
            Lang::English  => "Rename button",
            Lang::Chinese  => "更改按钮名称",
        }
    }

    pub fn tool_palette_rename_hint_text(self) -> &'static str {
        match self {
            Lang::Japanese => "空欄で非表示",
            Lang::English  => "Leave blank to hide",
            Lang::Chinese  => "留空以隐藏",
        }
    }

    pub fn tool_palette_rename_ok(self) -> &'static str {
        match self {
            Lang::Japanese => "OK",
            Lang::English  => "OK",
            Lang::Chinese  => "确定",
        }
    }

    pub fn tool_palette_rename_cancel(self) -> &'static str {
        match self {
            Lang::Japanese => "キャンセル",
            Lang::English  => "Cancel",
            Lang::Chinese  => "取消",
        }
    }

    pub fn tool_palette_slot_clear_label(self) -> &'static str {
        match self {
            Lang::Japanese => "空欄に戻す",
            Lang::English  => "Clear",
            Lang::Chinese  => "清空",
        }
    }
}

/// エクスプローラーのヘルプ（ツールチップ）1件分。タイトルは枠で囲って表示し、
/// 本文は（見出し, 本文）の節を行間を空けて並べる。見出しが空の節は本文のみ。
pub struct HelpDoc {
    pub title: &'static str,
    pub sections: &'static [(&'static str, &'static str)],
}

impl Lang {
    /// UIベースカラー切替ボタンの表示。現在のモード名を出す（押すと反対側へ切り替わる）。
    pub fn theme_button(self, mode: crate::ui_theme::ThemeMode) -> &'static str {
        use crate::ui_theme::ThemeMode;
        match (self, mode) {
            (Lang::Japanese, ThemeMode::Dark)  => "ダーク",
            (Lang::Japanese, ThemeMode::Light) => "ライト",
            (Lang::English,  ThemeMode::Dark)  => "Dark",
            (Lang::English,  ThemeMode::Light) => "Light",
            (Lang::Chinese,  ThemeMode::Dark)  => "深色",
            (Lang::Chinese,  ThemeMode::Light) => "浅色",
        }
    }

    pub fn help_toggle_button(self) -> &'static str {
        "[?]"
    }

    pub fn status_button(self) -> &'static str {
        "[stat]"
    }

    pub fn help_reload(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "リロード",
                sections: &[("", "リロードの実行")],
            },
            Lang::English => HelpDoc {
                title: "Reload",
                sections: &[("", "Runs a reload.")],
            },
            Lang::Chinese => HelpDoc {
                title: "重新加载",
                sections: &[("", "执行重新加载")],
            },
        }
    }

    pub fn help_sort_primary(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "ソート（第1）",
                sections: &[(
                    "",
                    "フォルダ内のアーカイブの並び順を、名前・日付・サイズから選びます。\n\
                     [昇順]／[降順]で並びの向きを切り替えます。選択中の項目は青で表示されます。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Sort (primary)",
                sections: &[(
                    "",
                    "Choose how archives in the folder are ordered: by name, date or size.\n\
                     [Asc]/[Desc] switches the direction. The selected item is shown in blue.",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "排序（第1）",
                sections: &[(
                    "",
                    "从名称、日期、大小中选择文件夹内压缩包的排列顺序。\n\
                     [升序]/[降序]切换排列方向。选中的项目以蓝色显示。",
                )],
            },
        }
    }

    pub fn help_sort_rating(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "ソート（第2：スコア・訪問回数）",
                sections: &[
                    (
                        "",
                        "スコア（評価）または訪問回数で並べ替えます。ONの間はこちらが主軸になり、\n\
                         第1ソート（名前・日付・サイズ）は同順位のときのサブ条件になります。\n\
                         ONのとき赤く表示されます。[昇順]／[降順]は第2ソートがONのときだけ使えます。",
                    ),
                    (
                        "■ もう一度押すとOFF",
                        "押し下げ中（赤）のボタンをもう一度押すと第2ソートがOFFになり、\n\
                         第1ソートだけの並びに戻ります。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Sort (secondary: score / visits)",
                sections: &[
                    (
                        "",
                        "Sorts by score (rating) or visit count. While ON it becomes the main key,\n\
                         and the primary sort (name / date / size) only breaks ties.\n\
                         Shown in red while ON. [Asc]/[Desc] works only while this sort is ON.",
                    ),
                    (
                        "■ Press again to turn OFF",
                        "Pressing the pressed (red) button again turns the secondary sort OFF\n\
                         and returns to the primary sort only.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "排序（第2：评分・访问次数）",
                sections: &[
                    (
                        "",
                        "按评分或访问次数排序。开启期间它是主排序键，\n\
                         第1排序（名称・日期・大小）仅在并列时作为次要条件。\n\
                         开启时显示为红色。[升序]/[降序]仅在第2排序开启时可用。",
                    ),
                    (
                        "■ 再按一次即关闭",
                        "再次按下已按下（红色）的按钮，第2排序即关闭，\n\
                         恢复为仅第1排序。",
                    ),
                ],
            },
        }
    }

    // ── カード帯の設定ダイアログ ──

    /// メニューバーの[カード帯設定]ボタン（カード帯の設定ダイアログを開く）。
    pub fn card_band_button(self) -> &'static str {
        match self {
            Lang::Japanese => "カード帯設定",
            Lang::English  => "[Band Settings]",
            Lang::Chinese  => "信息带设置",
        }
    }

    pub fn band_dialog_title(self) -> &'static str {
        match self {
            Lang::Japanese => "カード帯の設定",
            Lang::English  => "Card band settings",
            Lang::Chinese  => "卡片信息带设置",
        }
    }

    pub fn band_classic_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "従来方式",
            Lang::English  => "Classic mode",
            Lang::Chinese  => "经典方式",
        }
    }

    pub fn band_custom_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "カスタム",
            Lang::English  => "Custom",
            Lang::Chinese  => "自定义",
        }
    }

    pub fn band_classic_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "こちらを採用する（カスタム側の内容は保持されます）",
            Lang::English  => "Use this mode (the custom layout is kept)",
            Lang::Chinese  => "采用此方式（自定义内容会保留）",
        }
    }

    pub fn band_custom_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "こちらを採用する（従来方式の選択は保持されます）",
            Lang::English  => "Use this mode (the classic selection is kept)",
            Lang::Chinese  => "采用此方式（经典方式的选择会保留）",
        }
    }

    pub fn band_limits(self, items: usize, max_items: usize, lines: usize, max_lines: usize) -> String {
        match self {
            Lang::Japanese => format!("要素制限数 {items}/{max_items}　行制限数 {lines}/{max_lines}"),
            Lang::English  => format!("Elements {items}/{max_items}   Lines {lines}/{max_lines}"),
            Lang::Chinese  => format!("元素上限 {items}/{max_items}　行数上限 {lines}/{max_lines}"),
        }
    }

    pub fn band_stack_empty(self) -> &'static str {
        match self {
            Lang::Japanese => "（要素ボタンを押して積む）",
            Lang::English  => "(press an element button to add it)",
            Lang::Chinese  => "（按元素按钮依次添加）",
        }
    }

    pub fn band_remove_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "この項目を削除",
            Lang::English  => "Remove this item",
            Lang::Chinese  => "删除此项",
        }
    }

    pub fn band_align_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "寄せを切替（左 → 中央 → 右 → 未設定）",
            Lang::English  => "Change alignment (Left -> Center -> Right -> Unset)",
            Lang::Chinese  => "切换对齐（左 → 居中 → 右 → 未设置）",
        }
    }

    /// 要素ボタン・スタック欄の名称。
    pub fn band_elem(self, e: crate::card_band::Elem) -> &'static str {
        use crate::card_band::Elem;
        match (self, e) {
            (Lang::Japanese, Elem::Date) => "日付",
            (Lang::Japanese, Elem::Title) => "タイトル",
            (Lang::Japanese, Elem::Size) => "サイズ",
            (Lang::Japanese, Elem::Stars) => "評価点★",
            (Lang::Japanese, Elem::Score) => "評価点数値",
            (Lang::Japanese, Elem::Visits) => "訪問回数",
            (Lang::Japanese, Elem::Space) => "空白",
            (Lang::Japanese, Elem::Newline) => "改行",
            (Lang::Japanese, Elem::Divider) => "区切りバー",
            (Lang::English, Elem::Date) => "Date",
            (Lang::English, Elem::Title) => "Title",
            (Lang::English, Elem::Size) => "Size",
            (Lang::English, Elem::Stars) => "Rating ★",
            (Lang::English, Elem::Score) => "Rating no.",
            (Lang::English, Elem::Visits) => "Visits",
            (Lang::English, Elem::Space) => "Space",
            (Lang::English, Elem::Newline) => "Newline",
            (Lang::English, Elem::Divider) => "Divider",
            (Lang::Chinese, Elem::Date) => "日期",
            (Lang::Chinese, Elem::Title) => "标题",
            (Lang::Chinese, Elem::Size) => "大小",
            (Lang::Chinese, Elem::Stars) => "评分★",
            (Lang::Chinese, Elem::Score) => "评分数值",
            (Lang::Chinese, Elem::Visits) => "访问次数",
            (Lang::Chinese, Elem::Space) => "空格",
            (Lang::Chinese, Elem::Newline) => "换行",
            (Lang::Chinese, Elem::Divider) => "分隔线",
        }
    }

    /// 寄せ属性の表示。未設定も明示する。
    pub fn band_align(self, a: crate::card_band::Align) -> &'static str {
        use crate::card_band::Align;
        match (self, a) {
            (Lang::Japanese, Align::Unset) => "未設定",
            (Lang::Japanese, Align::Left) => "左",
            (Lang::Japanese, Align::Center) => "中央",
            (Lang::Japanese, Align::Right) => "右",
            (Lang::English, Align::Unset) => "Unset",
            (Lang::English, Align::Left) => "Left",
            (Lang::English, Align::Center) => "Center",
            (Lang::English, Align::Right) => "Right",
            (Lang::Chinese, Align::Unset) => "未设置",
            (Lang::Chinese, Align::Left) => "左",
            (Lang::Chinese, Align::Center) => "居中",
            (Lang::Chinese, Align::Right) => "右",
        }
    }

    pub fn band_sample_heading(self) -> &'static str {
        match self {
            Lang::Japanese => "サンプル",
            Lang::English  => "Sample",
            Lang::Chinese  => "示例",
        }
    }

    pub fn band_sample_of_classic(self) -> &'static str {
        match self {
            Lang::Japanese => "（従来方式の内容）",
            Lang::English  => "(classic mode)",
            Lang::Chinese  => "（经典方式的内容）",
        }
    }

    pub fn band_sample_of_custom(self) -> &'static str {
        match self {
            Lang::Japanese => "（カスタムの内容）",
            Lang::English  => "(custom layout)",
            Lang::Chinese  => "（自定义的内容）",
        }
    }

    pub fn band_sample_title(self) -> &'static str {
        match self {
            Lang::Japanese => "サンプル_タイトル.zip",
            Lang::English  => "Sample_title.zip",
            Lang::Chinese  => "示例_标题.zip",
        }
    }

    pub fn band_sample_thumb(self) -> &'static str {
        match self {
            Lang::Japanese => "サムネイル",
            Lang::English  => "Thumbnail",
            Lang::Chinese  => "缩略图",
        }
    }

    /// 帯の背景の透過度ボタン（押すたびに10%ずつ変わる）。
    pub fn band_transparency_button(self, pct: u8) -> String {
        match self {
            Lang::Japanese => format!("透過度 {pct}%"),
            Lang::English  => format!("Transparency {pct}%"),
            Lang::Chinese  => format!("透明度 {pct}%"),
        }
    }

    pub fn band_transparency_tip(self) -> &'static str {
        match self {
            Lang::Japanese => "帯の背景の透過度です。押すたびに10%ずつ変わります（100%の次は0%）。従来方式・カスタム共通",
            Lang::English  => "Band background transparency. Changes by 10% per press (100% wraps to 0%). Applies to both modes",
            Lang::Chinese  => "信息带背景的透明度。每按一次变化10%（100%之后回到0%）。两种方式通用",
        }
    }

    pub fn band_confirm(self) -> &'static str {
        match self {
            Lang::Japanese => "確定",
            Lang::English  => "OK",
            Lang::Chinese  => "确定",
        }
    }

    pub fn band_cancel(self) -> &'static str {
        match self {
            Lang::Japanese => "キャンセル",
            Lang::English  => "Cancel",
            Lang::Chinese  => "取消",
        }
    }

    pub fn help_card_info(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "サムネ情報帯",
                sections: &[
                    (
                        "[カード帯設定]",
                        "サムネイル下部の帯の設定ダイアログを開きます。\n\
                         ・従来方式: 2つのボタンで、情報（OFF→名前→名前+日付→名前+日付+容量）と\n\
                         　評価（OFF→★→回数→★+回数）を切り替えます。\n\
                         ・カスタム: 日付・タイトル・サイズ・評価・訪問回数などの要素を押した順に積んで書式を作ります。\n\
                         　各要素は左・中央・右に寄せられます。\n\
                         見出しのボタンで、実際に使う方を選びます。透過度は両方に効きます。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Thumbnail info band",
                sections: &[
                    (
                        "[Band Settings]",
                        "Opens the settings dialog for the band under each thumbnail.\n\
                         - Classic mode: two buttons cycle the info (OFF -> Name -> Name+Date -> Name+Date+Size)\n\
                         \u{3000}and the rating (OFF -> Stars -> Visits -> Stars+Visits).\n\
                         - Custom: build the layout by adding elements (date, title, size, rating, visits...) in order.\n\
                         \u{3000}Each element can be aligned left, center or right.\n\
                         The heading buttons choose which one is used. Transparency applies to both.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "缩略图信息带",
                sections: &[
                    (
                        "[信息带设置]",
                        "打开缩略图下方信息带的设置对话框。\n\
                         ・经典方式：用两个按钮切换信息（关闭→名称→名称+日期→名称+日期+大小）\n\
                         　和评分（关闭→★→次数→★+次数）。\n\
                         ・自定义：按顺序添加日期、标题、大小、评分、访问次数等元素来组成格式。\n\
                         　各元素可靠左、居中或靠右。\n\
                         用标题按钮选择实际采用的方式。透明度对两种方式都有效。",
                    ),
                ],
            },
        }
    }

    pub fn help_view_toggles(self) -> HelpDoc {
        use crate::convenience_text::{DESC_FOLDER_BOOK, DESC_SCORING, DESC_TOOLBOX};
        match self {
            Lang::Japanese => HelpDoc {
                title: "便利機能ON/OFF設定",
                sections: &[
                    ("[フォルダ本アクセス]", DESC_FOLDER_BOOK[0]),
                    ("[スコアリング]", DESC_SCORING[0]),
                    ("[ツールボックス]", DESC_TOOLBOX[0]),
                ],
            },
            Lang::English => HelpDoc {
                title: "Convenience features ON/OFF",
                sections: &[
                    ("[Folder-as-Book]", DESC_FOLDER_BOOK[1]),
                    ("[Scoring]", DESC_SCORING[1]),
                    ("[Toolbox]", DESC_TOOLBOX[1]),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "便利功能 开/关 设置",
                sections: &[
                    ("[文件夹当书]", DESC_FOLDER_BOOK[2]),
                    ("[评分]", DESC_SCORING[2]),
                    ("[工具箱]", DESC_TOOLBOX[2]),
                ],
            },
        }
    }

    pub fn help_thumbnail_status(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "サムネイル状況",
                sections: &[
                    (
                        "サムネイル 現在数/総数",
                        "分子は、今の設定で生成済みのサムネイル数です。\n\
                         分母は、現在のフォルダ内のアーカイブ総数です。",
                    ),
                    (
                        "エラー N",
                        "サムネイルの生成に失敗した数です。0件のときは表示されません。",
                    ),
                    (
                        "新形式に更新中",
                        "サムネイルの設定を変えたときや、DBが新しい形式に変わったときに表示されます。\n\
                         旧形式のサムネイルを作り直している間、分子は作り直しが済んだ分だけ増えます。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Thumbnail status",
                sections: &[
                    (
                        "Thumbnails current/total",
                        "The numerator is the number of thumbnails already generated with the current settings.\n\
                         The denominator is the total number of archives in the current folder.",
                    ),
                    (
                        "Errors N",
                        "The number of archives whose thumbnail failed to generate. Hidden when 0.",
                    ),
                    (
                        "Updating to the new format",
                        "Shown after the thumbnail settings change, or when the DB moves to a new format.\n\
                         While old thumbnails are being rebuilt, the numerator only counts the rebuilt ones.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "缩略图状态",
                sections: &[
                    (
                        "缩略图 当前数/总数",
                        "分子是按当前设置已生成的缩略图数量。\n\
                         分母是当前文件夹内的压缩包总数。",
                    ),
                    (
                        "错误 N",
                        "缩略图生成失败的数量。为0时不显示。",
                    ),
                    (
                        "正在更新为新格式",
                        "更改缩略图设置，或数据库升级为新格式时显示。\n\
                         重建旧格式缩略图期间，分子只统计已重建完成的数量。",
                    ),
                ],
            },
        }
    }

    pub fn help_tab_favorites(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "お気に入り",
                sections: &[("", "登録したお気に入りを閲覧・管理できるタブです。")],
            },
            Lang::English => HelpDoc {
                title: "Favorites",
                sections: &[("", "A tab to browse and manage the favorites you have registered.")],
            },
            Lang::Chinese => HelpDoc {
                title: "收藏夹",
                sections: &[("", "用于浏览和管理已登记收藏的标签页。")],
            },
        }
    }

    pub fn help_tab_real(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "フォルダ",
                sections: &[("", "実ツリーに対応した、本アプリのデフォルトモードのタブです。")],
            },
            Lang::English => HelpDoc {
                title: "Folders",
                sections: &[("", "The app's default mode, matching the real folder tree.")],
            },
            Lang::Chinese => HelpDoc {
                title: "文件夹",
                sections: &[("", "对应实际目录树的标签页，是本应用的默认模式。")],
            },
        }
    }

    pub fn help_tab_search(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "検索",
                sections: &[
                    (
                        "",
                        "検索機能ですが万能ではありません。\n\
                         本アプリでサムネイルが作られたファイルのみを対象に検索をかけます。",
                    ),
                    (
                        "",
                        "フォルダが確定していれば、画面下部にある文字列検索（フィルタ）を\n\
                         利用するのも高速でおすすめです。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Search",
                sections: &[
                    (
                        "",
                        "A search feature, but not an all-purpose one.\n\
                         It only searches files whose thumbnails have been created by this app.",
                    ),
                    (
                        "",
                        "If you already know the folder, the text filter at the bottom of the\n\
                         screen is also fast and recommended.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "搜索",
                sections: &[
                    (
                        "",
                        "这是搜索功能，但并非万能。\n\
                         只会搜索本应用已生成缩略图的文件。",
                    ),
                    (
                        "",
                        "如果已确定文件夹，使用屏幕下方的文本过滤同样很快，推荐使用。",
                    ),
                ],
            },
        }
    }

    pub fn help_tab_tag_search(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "タグ検索",
                sections: &[
                    (
                        "",
                        "付けたタグから、フォルダをまたいでファイルを探します。\n\
                         タグを有効にするたびに、全ての有効タグを持つファイルへ絞り込みます。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Tag Search",
                sections: &[
                    (
                        "",
                        "Finds files across folders by their tags.\n\
                         Each time you enable a tag, the list narrows to files that have every enabled tag.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "标签搜索",
                sections: &[
                    (
                        "",
                        "根据已添加的标签跨文件夹查找文件。\n\
                         每启用一个标签，列表就会收窄为同时具有所有已启用标签的文件。",
                    ),
                ],
            },
        }
    }

    pub fn help_tab_virtual(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "仮想フォルダ",
                sections: &[
                    (
                        "",
                        "お気に入りがファイル単位であれば、こちらはフォルダ単位の\n\
                         お気に入り機能のようなものです。",
                    ),
                    (
                        "",
                        "閲覧不要なフォルダも削除（非表示にするだけ）できます。実ツリーのように、\n\
                         アクセスしなくてよいフォルダが常時表示されない点がメリットです。",
                    ),
                    (
                        "",
                        "アーカイブを扱う親フォルダが確定している方に、特におすすめです。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Virtual Folders",
                sections: &[
                    (
                        "",
                        "If Favorites work per file, this is something like a favorites feature\n\
                         per folder.",
                    ),
                    (
                        "",
                        "Folders you do not need to browse can be deleted (they are only hidden).\n\
                         Unlike the real tree, folders you never visit are not shown all the time.",
                    ),
                    (
                        "",
                        "Especially recommended if you already know the parent folders that hold your archives.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "虚拟文件夹",
                sections: &[
                    (
                        "",
                        "如果说收藏夹是以文件为单位，这里就相当于以文件夹为单位的收藏功能。",
                    ),
                    (
                        "",
                        "不需要浏览的文件夹也可以删除（只是隐藏）。与实际目录树不同，\n\
                         不必访问的文件夹不会一直显示，这是它的优点。",
                    ),
                    (
                        "",
                        "特别推荐给已确定存放压缩包的父文件夹的用户。",
                    ),
                ],
            },
        }
    }

    pub fn help_filter_text(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "文字列フィルタ",
                sections: &[
                    (
                        "",
                        "表示中のフォルダのアーカイブを、ファイル名で絞り込みます。\n\
                         チェックをONにすると有効になります。* ? [...] のワイルドカードが使えます。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Text filter",
                sections: &[
                    (
                        "",
                        "Narrows the archives of the folder being shown by file name.\n\
                         Turn the checkbox ON to enable it. Wildcards * ? [...] are supported.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "文本过滤",
                sections: &[
                    (
                        "",
                        "按文件名过滤当前显示文件夹中的压缩包。\n\
                         勾选复选框后生效。支持 * ? [...] 通配符。",
                    ),
                ],
            },
        }
    }

    pub fn help_filter_score(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "score filter",
                sections: &[
                    (
                        "",
                        "表示中のフォルダのアーカイブを、スコア（評価）で絞り込みます。\n\
                         チェックをONにすると有効になります。比較（== / <= / >=）と★の基準値を選びます。",
                    ),
                    (
                        "■ 未評価は対象外",
                        "有効中は、未評価のもの・一度も開いていないものは表示されません。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "score filter",
                sections: &[
                    (
                        "",
                        "Narrows the archives of the folder being shown by score (rating).\n\
                         Turn the checkbox ON to enable it. Pick a comparison (== / <= / >=) and a star value.",
                    ),
                    (
                        "■ Unrated items are excluded",
                        "While enabled, unrated archives and archives never opened are hidden.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "score filter",
                sections: &[
                    (
                        "",
                        "按评分过滤当前显示文件夹中的压缩包。\n\
                         勾选复选框后生效。选择比较符（== / <= / >=）和★基准值。",
                    ),
                    (
                        "■ 未评分的不在范围内",
                        "启用期间，未评分及从未打开过的压缩包不会显示。",
                    ),
                ],
            },
        }
    }

    pub fn help_search_base_dir(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "検索基底フォルダ",
                sections: &[
                    (
                        "■ 先にツリーで検索対象フォルダを選択",
                        "検索の起点になるフォルダです。この欄は直接入力できません。\n\
                         検索の前に、ツリー（またはドライブ一覧）で検索対象のフォルダを選んでください。\n\
                         選ばないと、意図しない場所（現在のフォルダなど）が検索されます。",
                    ),
                    (
                        "",
                        "「条件クリア」を押しても、この基点は消えません。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Search base folder",
                sections: &[
                    (
                        "■ Select the target folder in the tree first",
                        "The folder the search starts from. This field cannot be typed into.\n\
                         Before searching, pick the folder to search in the tree (or the drive list).\n\
                         If you do not, an unintended place (such as the current folder) is searched.",
                    ),
                    (
                        "",
                        "[Clear conditions] does not clear this base folder.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "搜索基准文件夹",
                sections: &[
                    (
                        "■ 请先在目录树中选择搜索目标文件夹",
                        "搜索的起点文件夹。此栏不能直接输入。\n\
                         搜索前，请先在目录树（或驱动器列表）中选好要搜索的文件夹。\n\
                         否则会搜索到非预期的位置（例如当前文件夹）。",
                    ),
                    (
                        "",
                        "点击“清除条件”不会清除此基准文件夹。",
                    ),
                ],
            },
        }
    }

    pub fn help_search_actions(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "検索の実行",
                sections: &[
                    ("[検索開始]", "入力した条件で検索を実行します。新モードの検索中は[中断]になり、押すと打ち切ります（それまでの結果は残ります）。検索は同時に1つだけで、別のタブに移っても裏で続きます。"),
                    ("[条件クリア]", "入力した条件を空に戻します。基底フォルダは消えません。"),
                ],
            },
            Lang::English => HelpDoc {
                title: "Running a search",
                sections: &[
                    ("[Start search]", "Runs a search with the entered conditions. While a New-mode search runs it becomes [Stop] and cancels it (results so far are kept). Only one search runs at a time, and it keeps going in the background when you switch tabs."),
                    ("[Clear conditions]", "Empties the entered conditions. The base folder is kept."),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "执行搜索",
                sections: &[
                    ("[开始搜索]", "按输入的条件执行搜索。新模式搜索期间按钮变为[中断]，点击后终止（已得到的结果保留）。同时只能进行一个搜索，切换到其他标签页后仍在后台继续。"),
                    ("[清除条件]", "清空输入的条件。基准文件夹不会被清除。"),
                ],
            },
        }
    }

    pub fn help_search_mode(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "検索モード",
                sections: &[
                    ("[新]", "登録済みの全ファイルを対象に探します。フォルダの指定は要りません。一度も開いていないフォルダのファイルは対象外です。"),
                    ("[旧（フォルダ指定）]", "基底フォルダ（とその下）のサムネイルDBを探す従来の検索です。フォルダを絞りたいときに使います。"),
                ],
            },
            Lang::English => HelpDoc {
                title: "Search mode",
                sections: &[
                    ("[New]", "Searches every registered file. No folder needed. Files in folders that have never been opened are not included."),
                    ("[Legacy (by folder)]", "The previous search over the thumbnail DBs of a base folder (and below). Use it to narrow to a folder."),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "搜索模式",
                sections: &[
                    ("[新]", "搜索所有已登记的文件，无需指定文件夹。从未打开过的文件夹中的文件不在范围内。"),
                    ("[旧（按文件夹）]", "按基准文件夹（及其子目录）的缩略图数据库搜索的旧方式。需要限定文件夹时使用。"),
                ],
            },
        }
    }

    pub fn help_search_new_conditions(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "検索条件（新）",
                sections: &[
                    (
                        "[検索文字列]",
                        "半角・全角スペースで区切った語のどれかに当たれば、ヒットします。\"サー クル\" のように引用符で囲むと、スペースを含む1語になります。ファイル名と、付いているタグの名前（別名も）の両方を、大文字小文字を区別せず部分一致で探します。空欄なら文字列の条件は無しです。",
                    ),
                    (
                        "[サイズ]",
                        "MB単位で下限・上限を指定します。空欄なら制限なしです。文字列との両方を満たすものが対象です。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Search conditions (New)",
                sections: &[
                    (
                        "[Search text]",
                        "A file matches if any word (separated by half/full-width spaces) hits. Quote words such as \"cir cle\" to keep the space. Both the file name and the names of its tags (aliases too) are searched, case-insensitively by substring. Empty means no text condition.",
                    ),
                    (
                        "[Size]",
                        "Set lower / upper limits in MB. Leave empty for no limit. Files must satisfy both the text and the size.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "搜索条件（新）",
                sections: &[
                    (
                        "[搜索文字]",
                        "以半角/全角空格分隔的词，任意一个命中即匹配。用引号括起来（如 \"社 团\"）可保留空格。同时在文件名与所带标签名（含别名）中，不区分大小写地按子串搜索。留空表示无文字条件。",
                    ),
                    (
                        "[大小]",
                        "以 MB 为单位指定下限和上限。留空表示不限。需同时满足文字和大小条件。",
                    ),
                ],
            },
        }
    }

    pub fn help_search_conditions(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "検索条件",
                sections: &[
                    (
                        "[ファイル名]",
                        "* ? [...] のワイルドカードが使えます。空欄なら全ファイルが対象です。",
                    ),
                    (
                        "[サブディレクトリを含む]",
                        "ONにすると、基底フォルダの下の階層もすべて検索します。",
                    ),
                    (
                        "[サイズ]",
                        "MB単位で下限・上限を指定します。空欄なら制限なしです。",
                    ),
                    (
                        "[日付]",
                        "更新日の範囲をカレンダーで指定します。空欄なら制限なしです。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Search conditions",
                sections: &[
                    (
                        "[File name]",
                        "Wildcards * ? [...] are supported. Leave empty to match all files.",
                    ),
                    (
                        "[Include subdirectories]",
                        "When ON, all levels below the base folder are searched too.",
                    ),
                    (
                        "[Size]",
                        "Set a lower and/or upper limit in MB. Empty means no limit.",
                    ),
                    (
                        "[Date]",
                        "Pick a modified-date range with the calendar. Empty means no limit.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "搜索条件",
                sections: &[
                    (
                        "[文件名]",
                        "支持 * ? [...] 通配符。留空则匹配所有文件。",
                    ),
                    (
                        "[包含子目录]",
                        "开启后，基准文件夹下的所有层级都会被搜索。",
                    ),
                    (
                        "[大小]",
                        "以MB为单位指定下限和上限。留空则不限制。",
                    ),
                    (
                        "[日期]",
                        "用日历指定修改日期范围。留空则不限制。",
                    ),
                ],
            },
        }
    }

    pub fn help_search_history(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "検索履歴",
                sections: &[(
                    "",
                    "実行した検索が新しい順に並びます。クリックすると、その検索結果を右側に表示します。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Search history",
                sections: &[(
                    "",
                    "Past searches are listed newest first. Click one to show its results on the right.",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "搜索历史",
                sections: &[(
                    "",
                    "已执行的搜索按时间由新到旧排列。点击某一项，即在右侧显示该次搜索的结果。",
                )],
            },
        }
    }

    pub fn help_tree_add_to_virtual(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "仮想フォルダに追加する",
                sections: &[(
                    "",
                    "選んだ実フォルダを、仮想フォルダへ登録します。\n\
                     行き先の仮想フォルダを選ぶ画面が開きます。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Add to virtual folders",
                sections: &[(
                    "",
                    "Registers the selected real folder into the virtual folders.\n\
                     A screen opens to choose the destination virtual folder.",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "添加到虚拟文件夹",
                sections: &[(
                    "",
                    "将所选的实际文件夹登记到虚拟文件夹。\n\
                     会打开选择目标虚拟文件夹的界面。",
                )],
            },
        }
    }

    pub fn help_tree_sort(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "ソート条件設定",
                sections: &[(
                    "",
                    "このツリーの並び順を設定するダイアログを開きます。\n\
                     並びのキー（名前・日付。仮想ツリーは登録順も含みます）と昇降順を選び、「適用」で保存されます。\n\
                     対象は右クリックしたツリー1つだけです。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Sort settings",
                sections: &[(
                    "",
                    "Opens a dialog to set the order of this tree.\n\
                     Pick a key (name, date; registration order too for the virtual tree) and a direction, then Apply to save.\n\
                     It affects only the tree you right-clicked.",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "排序条件设置",
                sections: &[(
                    "",
                    "打开设置此目录树排列顺序的对话框。\n\
                     选择排序键（名称、日期；虚拟树还有登记顺序）和升降序，点击“应用”即保存。\n\
                     只对右键点击的那一棵树生效。",
                )],
            },
        }
    }

    pub fn help_vmenu_rename(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "名前を変更",
                sections: &[(
                    "",
                    "仮想フォルダの表示名を変更します（F2キーでも開けます）。\n\
                     変わるのは仮想側の名前だけで、実フォルダの名前・場所は変わりません。\n\
                     ルート（/）は対象外です。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Rename",
                sections: &[(
                    "",
                    "Changes the display name of the virtual folder (F2 also opens it).\n\
                     Only the virtual name changes; the real folder's name and location stay the same.\n\
                     The root (/) is excluded.",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "重命名",
                sections: &[(
                    "",
                    "更改虚拟文件夹的显示名称（也可按F2键）。\n\
                     只改变虚拟侧的名称，实际文件夹的名称和位置不变。\n\
                     根（/）不在范围内。",
                )],
            },
        }
    }

    pub fn help_vmenu_sync(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "実ツリーと同期",
                sections: &[
                    (
                        "",
                        "このフォルダの実パスまで、実ツリーを展開して選択表示にします。\n\
                         中央のカード欄の表示は変わりません。",
                    ),
                    (
                        "",
                        "実ツリーが別のドライブを表示しているときは、ツリーのルートをそのドライブへ切り替えます。",
                    ),
                    (
                        "■ グレーアウトする場合",
                        "ルート（/）と、実フォルダにたどり着けないリンク切れのフォルダです。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Sync with real tree",
                sections: &[
                    (
                        "",
                        "Expands the real tree down to this folder's real path and highlights it.\n\
                         The cards in the center do not change.",
                    ),
                    (
                        "",
                        "If the real tree shows another drive, its root is switched to that drive.",
                    ),
                    (
                        "■ Grayed out for",
                        "The root (/) and broken-link folders whose real folder cannot be reached.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "与实际目录树同步",
                sections: &[
                    (
                        "",
                        "在实际目录树中展开到此文件夹的实际路径并选中。\n\
                         中央卡片区的显示不会改变。",
                    ),
                    (
                        "",
                        "如果实际目录树显示的是其他驱动器，会把树的根切换到该驱动器。",
                    ),
                    (
                        "■ 显示为灰色的情况",
                        "根（/）以及无法到达实际文件夹的失效链接文件夹。",
                    ),
                ],
            },
        }
    }

    pub fn help_vmenu_open_in_folders(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "フォルダタブで開く",
                sections: &[
                    (
                        "",
                        "フォルダタブへ移動し、この実フォルダを開きます。中央のカード欄もその実フォルダに切り替わります。",
                    ),
                    (
                        "■ 「実ツリーと同期」との違い",
                        "同期はタブを移らず、カード欄も変えません。こちらはタブを移ってカード欄も実フォルダになります。",
                    ),
                    (
                        "■ グレーアウトする場合",
                        "ルート（/）と、実フォルダにたどり着けないリンク切れのフォルダです。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Open in Folders tab",
                sections: &[
                    (
                        "",
                        "Moves to the Folders tab and opens this real folder. The cards in the center switch to that real folder too.",
                    ),
                    (
                        "■ Difference from \"Sync with real tree\"",
                        "Sync stays on the tab and leaves the cards alone. This one moves to the tab and shows the real folder in the cards.",
                    ),
                    (
                        "■ Grayed out for",
                        "The root (/) and broken-link folders whose real folder cannot be reached.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "在文件夹标签中打开",
                sections: &[
                    (
                        "",
                        "切换到文件夹标签并打开此实际文件夹。中央卡片区也会切换为该实际文件夹。",
                    ),
                    (
                        "■ 与“与实际目录树同步”的区别",
                        "同步不切换标签，也不改变卡片区。此项会切换标签，并让卡片区显示实际文件夹。",
                    ),
                    (
                        "■ 显示为灰色的情况",
                        "根（/）以及无法到达实际文件夹的失效链接文件夹。",
                    ),
                ],
            },
        }
    }

    pub fn help_vmenu_register(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "実フォルダ登録",
                sections: &[(
                    "",
                    "実フォルダを選んで、この仮想フォルダの下に登録します。\n\
                     登録の前に確認画面が出て、内容を評価してから登録されます。\n\
                     ルート（/）の下にも登録できます。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Register real folder",
                sections: &[(
                    "",
                    "Pick a real folder and register it under this virtual folder.\n\
                     A confirmation screen appears first, and the content is evaluated before registering.\n\
                     You can register under the root (/) too.",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "登记实际文件夹",
                sections: &[(
                    "",
                    "选择一个实际文件夹，登记到此虚拟文件夹之下。\n\
                     登记前会出现确认画面，并先评估内容再登记。\n\
                     也可以登记到根（/）之下。",
                )],
            },
        }
    }

    pub fn help_vmenu_register_subs(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "実パスのサブフォルダを一括登録",
                sections: &[(
                    "",
                    "このフォルダの実フォルダにあるサブフォルダを調べて、まだ登録されていないものを\n\
                     このフォルダの子として登録します。登録済みのものはそのままです。\n\
                     実フォルダにたどり着けないリンク切れと、ルート（/）では使えません。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Register real subfolders",
                sections: &[(
                    "",
                    "Looks at the subfolders in this folder's real folder and registers the ones\n\
                     not yet registered as children of this folder. Registered ones are left as is.\n\
                     Not available for broken links and the root (/).",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "批量登记实际路径的子文件夹",
                sections: &[(
                    "",
                    "检查此文件夹的实际文件夹中的子文件夹，把尚未登记的\n\
                     登记为此文件夹的子级。已登记的保持不变。\n\
                     失效链接和根（/）不可使用。",
                )],
            },
        }
    }

    pub fn help_vmenu_delete(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "フォルダ削除",
                sections: &[
                    (
                        "",
                        "この仮想フォルダを一覧から外します（非表示にするだけ）。\n\
                         実フォルダには一切触れません。リンク切れのフォルダも削除できます。",
                    ),
                    (
                        "■ 下の階層も一緒に消える",
                        "このフォルダの下に登録されている仮想フォルダも、すべて連動して消えます。",
                    ),
                    (
                        "■ グレーアウトする場合",
                        "ルート（/）です。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Delete virtual folder",
                sections: &[
                    (
                        "",
                        "Removes this virtual folder from the list (it is only hidden).\n\
                         The real folder is never touched. Broken-link folders can be deleted too.",
                    ),
                    (
                        "■ Lower levels go with it",
                        "All virtual folders registered under this folder are removed as well.",
                    ),
                    (
                        "■ Grayed out for",
                        "The root (/).",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "删除文件夹",
                sections: &[
                    (
                        "",
                        "将此虚拟文件夹从列表中移除（只是隐藏）。\n\
                         完全不会触及实际文件夹。失效链接的文件夹也可以删除。",
                    ),
                    (
                        "■ 下级一并删除",
                        "登记在此文件夹之下的虚拟文件夹也会全部连带删除。",
                    ),
                    (
                        "■ 显示为灰色的情况",
                        "根（/）。",
                    ),
                ],
            },
        }
    }

    pub fn help_virtual_node(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "仮想フォルダ",
                sections: &[
                    ("[クリック]", "中央のカード欄に、このフォルダの中身を表示します。"),
                    ("[▶ ／ ▼]", "下の階層を開閉します。"),
                    (
                        "[右クリック]",
                        "名前変更・実ツリーと同期・フォルダタブで開く・実フォルダ登録・実サブフォルダの一括登録・削除のメニューを出します。",
                    ),
                    (
                        "[⚠ 名前]",
                        "名前の前に⚠がついたものは、実フォルダにたどり着けないリンク切れです。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Virtual folder",
                sections: &[
                    ("[Click]", "Shows the contents of this folder in the center cards."),
                    ("[▶ / ▼]", "Expands or collapses the lower levels."),
                    (
                        "[Right-click]",
                        "Opens the menu: rename, sync with real tree, open in Folders tab, register real folder, register real subfolders, delete.",
                    ),
                    (
                        "[⚠ name]",
                        "A name prefixed with ⚠ is a broken link whose real folder cannot be reached.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "虚拟文件夹",
                sections: &[
                    ("[单击]", "在中央卡片区显示此文件夹的内容。"),
                    ("[▶ / ▼]", "展开或折叠下级。"),
                    (
                        "[右键]",
                        "弹出菜单：重命名、与实际目录树同步、在文件夹标签中打开、登记实际文件夹、批量登记实际子文件夹、删除。",
                    ),
                    (
                        "[⚠ 名称]",
                        "名称前带⚠的是无法到达实际文件夹的失效链接。",
                    ),
                ],
            },
        }
    }

    pub fn help_fav_add(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "お気に入りフォルダの新規作成",
                sections: &[("", "お気に入りフォルダを新しく作ります。名前・マーカー・色を決めます。")],
            },
            Lang::English => HelpDoc {
                title: "New favorites folder",
                sections: &[("", "Creates a new favorites folder. Set its name, marker and color.")],
            },
            Lang::Chinese => HelpDoc {
                title: "新建收藏文件夹",
                sections: &[("", "新建收藏文件夹。设定名称、标记和颜色。")],
            },
        }
    }

    pub fn help_fav_rename(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "プロパティの変更 (F2)",
                sections: &[("", "お気に入りフォルダの名前を変更します。ダイアログでマーカーと色も変えられます。")],
            },
            Lang::English => HelpDoc {
                title: "Edit Properties (F2)",
                sections: &[("", "Renames the favorites folder. The dialog also lets you change its marker and color.")],
            },
            Lang::Chinese => HelpDoc {
                title: "修改属性 (F2)",
                sections: &[("", "更改收藏文件夹的名称。在对话框中还可以更改标记和颜色。")],
            },
        }
    }

    pub fn help_fav_delete(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "お気に入りフォルダの削除",
                sections: &[("", "お気に入りフォルダを削除します（確認あり）。所属するファイルの登録も解除されます。")],
            },
            Lang::English => HelpDoc {
                title: "Delete Favorite Folder",
                sections: &[("", "Deletes the favorites folder (with confirmation). Files assigned to it are unassigned too.")],
            },
            Lang::Chinese => HelpDoc {
                title: "删除收藏夹",
                sections: &[("", "删除收藏文件夹（有确认）。所属文件的收藏关系也会被解除。")],
            },
        }
    }

    pub fn help_card_open_folder(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "現在のフォルダをファイラーで開く",
                sections: &[(
                    "",
                    "OS標準のファイラーで、いま表示しているフォルダ（現在のフォルダ）を開きます。\n\
                     右クリックしたカード自体ではなく、表示中のフォルダが対象になります。\n\
                     右クリックしたフォルダ自身を開くには「このフォルダを開く」を使います。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Open Current Folder",
                sections: &[(
                    "",
                    "Opens the folder currently shown (the current folder) in the OS file manager.\n\
                     The target is the folder being shown, not the card you right-clicked.\n\
                     To open the right-clicked folder itself, use \"Open This Folder\".",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "打开当前文件夹",
                sections: &[(
                    "",
                    "用系统文件管理器打开当前显示的文件夹（当前文件夹）。\n\
                     对象是当前显示的文件夹，而不是右键点击的那张卡片。\n\
                     要打开右键点击的文件夹本身，请使用“打开此文件夹”。",
                )],
            },
        }
    }

    pub fn help_card_reveal(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "選択した項目を維持したままファイラーで開く",
                sections: &[
                    (
                        "",
                        "アプリで選択中のファイルを、OS標準のファイラーでも選択した状態にして、その親フォルダを開きます。\n\
                         このアプリは読み取り専用のため、ファイルの削除や整理はファイラー側で行います。",
                    ),
                    (
                        "■ 複数選択中",
                        "「複数選択した項目」か「ホバーした単体のファイル」かを選ぶダイアログが出ます。\n\
                         選択が複数のフォルダにまたがる場合は、フォルダごとにファイラーが開きます（10フォルダまで）。",
                    ),
                    (
                        "■ 選択状態にできないとき",
                        "ファイラーが対応していない環境では、親フォルダだけを開いてトーストで知らせます。\n\
                         Linuxの Nautilus は同一フォルダの複数選択を1つのウィンドウで再現できないため、\n\
                         同じフォルダのファイルが2つ以上あるときは親フォルダだけを開きます。\n\
                         （Nautilus 以外のファイラーは全ファイルをそのまま渡します。挙動はファイラー次第）\n\
                         選択が実際に反映されたかどうかは、アプリからは確認できません。",
                    ),
                    (
                        "■ 除外・グレーアウト",
                        "ネットワークパス上のファイルはリストから除外して実行します（黄字で表示）。\n\
                         選択が10フォルダを超える場合はグレーアウトします（赤字で表示）。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Open in File Manager with Selection Kept",
                sections: &[
                    (
                        "",
                        "Opens the parent folder in the OS file manager with the files you selected here also selected there.\n\
                         This app is read-only, so deleting or organizing files is done in the file manager.",
                    ),
                    (
                        "■ With a multi-selection",
                        "A dialog asks whether to open the selected items or only the hovered file.\n\
                         If the selection spans several folders, one file manager window opens per folder (up to 10).",
                    ),
                    (
                        "■ When selection is not possible",
                        "If the file manager does not support it, only the parent folder is opened and a toast tells you.\n\
                         Nautilus on Linux cannot show several files of one folder selected in a single window,\n\
                         so when a folder has two or more of the files, only the parent folder is opened.\n\
                         (Other file managers receive all files as-is; behavior depends on the file manager.)\n\
                         The app cannot verify whether the selection was actually applied.",
                    ),
                    (
                        "■ Excluded / grayed out",
                        "Files on network paths are removed from the list before opening (shown in yellow).\n\
                         The item is grayed out when the selection spans more than 10 folders (shown in red).",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "保持选中项并在文件管理器中打开",
                sections: &[
                    (
                        "",
                        "在系统文件管理器中打开所在的父文件夹，并同时选中此处选中的文件。\n\
                         本应用为只读，删除或整理文件请在文件管理器中进行。",
                    ),
                    (
                        "■ 多选时",
                        "会弹出对话框，选择打开“多选的项目”还是“悬停的单个文件”。\n\
                         若选择跨越多个文件夹，则每个文件夹打开一个文件管理器（最多10个）。",
                    ),
                    (
                        "■ 无法选中时",
                        "文件管理器不支持时，仅打开父文件夹并以提示告知。\n\
                         Linux 的 Nautilus 无法在一个窗口中同时选中同一文件夹的多个文件，\n\
                         因此同一文件夹有两个以上文件时，仅打开父文件夹。\n\
                         （其他文件管理器会收到全部文件，行为取决于文件管理器。）\n\
                         应用无法确认选中是否真正生效。",
                    ),
                    (
                        "■ 排除/置灰",
                        "网络路径上的文件会从列表中排除后执行（黄字显示）。\n\
                         选择超过10个文件夹时该项置灰（红字显示）。",
                    ),
                ],
            },
        }
    }

    pub fn help_open_parent_folder(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "このファイルの親フォルダを開く",
                sections: &[
                    (
                        "",
                        "OS標準のファイラーで、このファイルがあるフォルダ（親フォルダ）を開きます。\n\
                         お気に入り・検索結果の一覧は複数のフォルダにまたがるため、カードごとに開く先が違います。",
                    ),
                    (
                        "■ グレーアウトする場合",
                        "複数選択中、ネットワークパス上のファイル、親フォルダが存在しない場合です。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Open This File's Parent Folder",
                sections: &[
                    (
                        "",
                        "Opens the folder that contains this file (its parent folder) in the OS file manager.\n\
                         Favorites and search results span many folders, so the target differs per card.",
                    ),
                    (
                        "■ When it is grayed out",
                        "While multiple items are selected, for files on a network path, or when the parent folder does not exist.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "打开此文件的父文件夹",
                sections: &[
                    (
                        "",
                        "用系统文件管理器打开此文件所在的文件夹（父文件夹）。\n\
                         收藏和搜索结果跨越多个文件夹，因此每张卡片打开的位置不同。",
                    ),
                    (
                        "■ 变灰的情况",
                        "多选时、位于网络路径上的文件、父文件夹不存在时。",
                    ),
                ],
            },
        }
    }

    pub fn help_open_this_folder(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "このフォルダをファイラーで開く",
                sections: &[
                    (
                        "",
                        "OS標準のファイラーで、右クリックしたフォルダ自身を開きます。\n\
                         表示中のフォルダを開く「現在のフォルダを開く」とは対象が違います。",
                    ),
                    (
                        "■ グレーアウトする場合",
                        "ネットワークパス上のフォルダ、実フォルダに辿れない仮想ノード（ルート・リンク切れ）です。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Open This Folder",
                sections: &[
                    (
                        "",
                        "Opens the right-clicked folder itself in the OS file manager.\n\
                         Unlike \"Open Current Folder\", the target is not the folder being shown.",
                    ),
                    (
                        "■ When it is grayed out",
                        "Folders on a network path, and virtual nodes without a real folder (root, broken links).",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "打开此文件夹",
                sections: &[
                    (
                        "",
                        "用系统文件管理器打开右键点击的文件夹本身。\n\
                         与“打开当前文件夹”不同，对象不是当前显示的文件夹。",
                    ),
                    (
                        "■ 变灰的情况",
                        "网络路径上的文件夹，以及没有实际文件夹的虚拟节点（根、链接失效）。",
                    ),
                ],
            },
        }
    }

    pub fn help_card_favorite(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "お気に入り詳細設定",
                sections: &[
                    (
                        "",
                        "このファイルをお気に入りに登録・解除し、登録先のお気に入りフォルダを選びます。",
                    ),
                    (
                        "■ 複数選択しているとき",
                        "選択中のすべてのファイルが対象になります。ダイアログには、全員に共通するお気に入りフォルダだけが出ます。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Favorite details",
                sections: &[
                    (
                        "",
                        "Adds or removes this file from favorites and picks the favorites folders it belongs to.",
                    ),
                    (
                        "■ With multiple selection",
                        "All selected files are targeted. The dialog only shows the favorites folders shared by all of them.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "收藏详细设置",
                sections: &[
                    (
                        "",
                        "将此文件加入或移出收藏，并选择其所属的收藏文件夹。",
                    ),
                    (
                        "■ 多选时",
                        "所有选中的文件都是对象。对话框中只显示所有文件共有的收藏文件夹。",
                    ),
                ],
            },
        }
    }

    pub fn help_card_sort(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "ソート条件...",
                sections: &[
                    (
                        "",
                        "このアーカイブをビューアーで開いたときの、ページの並び順を保存します。\n\
                         キーは名前／自然数／日付、向きは昇順／降順から選択可能。\n\
                         「未定義に戻す」で保存条件を消せます。",
                    ),
                    (
                        "■ 複数選択しているとき",
                        "選択中のすべてのアーカイブに一括で適用します。\n\
                         フォルダ、単体の画像、開けないアーカイブは対象外です。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Sort condition...",
                sections: &[
                    (
                        "",
                        "Saves the page order used when this archive is opened in the viewer.\n\
                         Pick a key (name / natural / date) and a direction (asc / desc).\n\
                         \"Reset to undefined\" removes the saved condition (with confirmation; also for files open in the viewer).\n\
                         Apply may be overwritten by the viewer's own condition when a file open in the viewer is closed.",
                    ),
                    (
                        "■ With multiple selection",
                        "Applied to all selected archives at once.\n\
                         Folders, single images and archives that cannot be opened are excluded.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "排序条件...",
                sections: &[
                    (
                        "",
                        "保存在查看器中打开此压缩包时的页面排列顺序。\n\
                         排序键可选名称/自然数/日期，方向可选升序/降序。\n\
                         “恢复为未定义”可删除已保存的条件（需确认；在查看器中打开的文件也会解除）。\n\
                         应用时，在查看器中打开的文件关闭时可能被查看器一侧的条件覆盖。",
                    ),
                    (
                        "■ 多选时",
                        "一次性应用到所有选中的压缩包。\n\
                         文件夹、单张图片和无法打开的压缩包不在范围内。",
                    ),
                ],
            },
        }
    }

    pub fn help_card_bookmark(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "しおり保存...",
                sections: &[
                    (
                        "",
                        "このアーカイブで、しおりを保存するかどうかを切り替えます。\n\
                         ONだと、途中で閉じた位置を覚えておき、次に開いたときにその位置へ自動で戻ります。",
                    ),
                    (
                        "■ 複数選択しているとき",
                        "選択中のすべてのアーカイブに一括で適用します。\n\
                         フォルダ、単体の画像、開けないアーカイブは対象外です。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Save bookmark...",
                sections: &[
                    (
                        "",
                        "Switches whether a bookmark is saved for this archive.\n\
                         When ON, the position where you closed it is remembered and restored the next time you open it.",
                    ),
                    (
                        "■ With multiple selection",
                        "Applied to all selected archives at once.\n\
                         Folders, single images and archives that cannot be opened are excluded.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "保存书签...",
                sections: &[
                    (
                        "",
                        "切换是否为此压缩包保存书签。\n\
                         开启后会记住中途关闭时的位置，下次打开时自动回到该位置。",
                    ),
                    (
                        "■ 多选时",
                        "一次性应用到所有选中的压缩包。\n\
                         文件夹、单张图片和无法打开的压缩包不在范围内。",
                    ),
                ],
            },
        }
    }

    pub fn help_card_spread(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "見開き設定...",
                sections: &[
                    (
                        "",
                        "このアーカイブを開くときの表示モード（単ページ／右綴じ／左綴じ）と、\n\
                         1ページ目の扱い（単ページとして開く／最初から見開きで開く）を保存します。",
                    ),
                    (
                        "■ 複数選択しているとき",
                        "選択中のすべてのアーカイブに一括で適用します。\n\
                         フォルダ、単体の画像、開けないアーカイブは対象外です。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Spread settings...",
                sections: &[
                    (
                        "",
                        "Saves the display mode used when opening this archive (single page / right binding / left binding)\n\
                         and how the first page is treated (open as a single page / open as a spread from the start).",
                    ),
                    (
                        "■ With multiple selection",
                        "Applied to all selected archives at once.\n\
                         Folders, single images and archives that cannot be opened are excluded.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "跨页设置...",
                sections: &[
                    (
                        "",
                        "保存打开此压缩包时的显示模式（单页/右开本/左开本），\n\
                         以及首页的处理方式（首页按单页打开/从一开始就按跨页打开）。",
                    ),
                    (
                        "■ 多选时",
                        "一次性应用到所有选中的压缩包。\n\
                         文件夹、单张图片和无法打开的压缩包不在范围内。",
                    ),
                ],
            },
        }
    }

    pub fn help_card_rating(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "スコアの設定...",
                sections: &[
                    (
                        "",
                        "このアーカイブのスコア（評価）を★0.5〜★5.0の範囲で手動設定します。\n\
                         「未評価」を選ぶと評価を消します。",
                    ),
                    (
                        "■ 複数選択しているとき",
                        "スコアの復元はできないため、どのラジオボタンも選択されていない状態で開きます。\n\
                         未選択のままOKを押しても何も変更しません（誤操作防止）。\n\
                         フォルダ、単体の画像、開けないアーカイブは対象外です。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Score setting...",
                sections: &[
                    (
                        "",
                        "Manually sets this archive's score in the ★0.5–★5.0 range.\n\
                         Choosing \"Unrated\" clears the score.",
                    ),
                    (
                        "■ With multiple selection",
                        "Since the current score cannot be restored, the dialog opens with no radio button selected.\n\
                         Pressing OK while nothing is selected changes nothing (mis-operation guard).\n\
                         Folders, single images and archives that cannot be opened are excluded.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "评分设置...",
                sections: &[
                    (
                        "",
                        "手动设置此压缩包的评分（★0.5〜★5.0）。\n\
                         选择“未评价”可清除评分。",
                    ),
                    (
                        "■ 多选时",
                        "由于无法恢复原评分，对话框打开时不选中任何单选按钮。\n\
                         未选择任何项时点击确定不会做任何更改（防误操作）。\n\
                         文件夹、单张图片和无法打开的压缩包不在范围内。",
                    ),
                ],
            },
        }
    }

    pub fn help_fav_detail_enable(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "お気に入り登録の最終確認",
                sections: &[(
                    "",
                    "ここにチェックが入っていないと、お気に入りには登録されません。",
                )],
            },
            Lang::English => HelpDoc {
                title: "Final confirmation of the favorite",
                sections: &[(
                    "",
                    "Unless this is checked, the file is not registered as a favorite.",
                )],
            },
            Lang::Chinese => HelpDoc {
                title: "收藏登记的最终确认",
                sections: &[(
                    "",
                    "如果没有勾选此项，就不会登记为收藏。",
                )],
            },
        }
    }

    pub fn help_fav_detail_folders(self) -> HelpDoc {
        match self {
            Lang::Japanese => HelpDoc {
                title: "お気に入りフォルダ設定",
                sections: &[
                    ("[左]", "選択可能なお気に入りフォルダの一覧です。"),
                    ("[右]", "このファイルが属しているお気に入りフォルダの一覧です。"),
                    (
                        "■ 右側が空のとき",
                        "右側にひとつも選択がない場合は、未整理のお気に入りとして分類されます。",
                    ),
                    (
                        "■ 複数のフォルダに属せる",
                        "このお気に入りフォルダは、一度に多数のフォルダに属することができます。",
                    ),
                ],
            },
            Lang::English => HelpDoc {
                title: "Favorites folder settings",
                sections: &[
                    ("[Left]", "The list of favorites folders you can choose from."),
                    ("[Right]", "The list of favorites folders this file belongs to."),
                    (
                        "■ When the right side is empty",
                        "If nothing is selected on the right, the file is classified as an unsorted favorite.",
                    ),
                    (
                        "■ Can belong to several folders",
                        "A favorite can belong to many favorites folders at once.",
                    ),
                ],
            },
            Lang::Chinese => HelpDoc {
                title: "收藏文件夹设置",
                sections: &[
                    ("[左]", "可选择的收藏文件夹列表。"),
                    ("[右]", "此文件所属的收藏文件夹列表。"),
                    (
                        "■ 右侧为空时",
                        "如果右侧一项都没有选择，则归类为未整理的收藏。",
                    ),
                    (
                        "■ 可同时属于多个文件夹",
                        "一个收藏可以同时属于多个收藏文件夹。",
                    ),
                ],
            },
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);
/// 「日中（テスト）」表示か。オンのとき、基準の言語は日本語（`t()` は日本語を返す）。
static BILINGUAL: AtomicBool = AtomicBool::new(false);

/// 表示の言語。3言語に、「日中（テスト）」（中国語で表示し、ホバーだけ日本語で出して、訳を確認するための表示）を足した4つ。
/// 日中（テスト）に対応するのは、`tr`・`render` を通す文言だけ。それ以外の文言は、日本語のまま出る。
/// ホバーの文言は、`as_ja` で包むと、日中（テスト）でも日本語で出る。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Ja,
    En,
    Zh,
    JaZh,
}

impl Display {
    #[cfg(test)]
    pub const ALL: [Display; 4] = [Display::Ja, Display::En, Display::Zh, Display::JaZh];

    pub fn native_name(self) -> &'static str {
        match self {
            Display::Ja => "日本語",
            Display::En => "English",
            Display::Zh => "中文",
            Display::JaZh => "日中（テスト）",
        }
    }

    /// 切り替えボタンを押したときの、次の表示（日本語 → English → 中文 → 日本語）。
    /// 「日中（テスト）」はボタンの順には入れない。使うときは、state の `lang=jazh` を手で書く（訳の確認用の隠しモード）。
    pub fn next(self) -> Display {
        match self {
            Display::Ja => Display::En,
            Display::En => Display::Zh,
            Display::Zh | Display::JaZh => Display::Ja,
        }
    }

    /// state に保存する文字列。
    pub fn code(self) -> &'static str {
        match self {
            Display::Ja => "ja",
            Display::En => "en",
            Display::Zh => "cn",
            Display::JaZh => "jazh",
        }
    }

    pub fn from_code(code: &str) -> Display {
        match code {
            "en" => Display::En,
            "cn" => Display::Zh,
            "jazh" => Display::JaZh,
            _ => Display::Ja,
        }
    }
}

/// いまの言語（日中（テスト）のときは、基準の日本語）。
pub fn t() -> Lang {
    Lang::from_u8(LANG.load(Ordering::Relaxed))
}

thread_local! {
    /// `with_display` の中だけ Some。このスレッドにしか効かない。
    static FORCE: std::cell::Cell<Option<Display>> = const { std::cell::Cell::new(None) };
}

/// `f` の中で作る文言を、いまの表示にかかわらず `d` にする（テストや、日中（テスト）のホバー用）。
pub fn with_display<R>(d: Display, f: impl FnOnce() -> R) -> R {
    let before = FORCE.with(|c| c.replace(Some(d)));
    let r = f();
    FORCE.with(|c| c.set(before));
    r
}

/// ホバー用。日中（テスト）のときだけ、`f` の中で作る文言を日本語にする。ほかの表示（日本語・English・中文）では、そのままの言語。
pub fn as_ja<R>(f: impl FnOnce() -> R) -> R {
    if display() == Display::JaZh {
        with_display(Display::Ja, f)
    } else {
        f()
    }
}

pub fn display() -> Display {
    if let Some(d) = FORCE.with(|c| c.get()) {
        return d;
    }
    if BILINGUAL.load(Ordering::Relaxed) {
        return Display::JaZh;
    }
    match t() {
        Lang::Japanese => Display::Ja,
        Lang::English => Display::En,
        Lang::Chinese => Display::Zh,
    }
}

pub fn set_display(d: Display) {
    BILINGUAL.store(d == Display::JaZh, Ordering::Relaxed);
    let lang = match d {
        Display::Ja | Display::JaZh => Lang::Japanese,
        Display::En => Lang::English,
        Display::Zh => Lang::Chinese,
    };
    LANG.store(lang.as_u8(), Ordering::Relaxed);
}

pub fn set_from_code(code: &str) {
    set_display(Display::from_code(code));
}

pub fn lang_code() -> &'static str {
    display().code()
}

/// 言語 `l` の文言を返す（日中（テスト）の併記はしない。`render` の中で使う）。
pub fn pick(l: Lang, ja: &'static str, en: &'static str, zh: &'static str) -> &'static str {
    match l {
        Lang::Japanese => ja,
        Lang::English => en,
        Lang::Chinese => zh,
    }
}

/// 3言語の文言から、`d` に合うものを返す（固定文言用）。日中（テスト）は、中国語。
pub fn tr_for(d: Display, ja: &'static str, en: &'static str, zh: &'static str) -> &'static str {
    match d {
        Display::Ja => ja,
        Display::En => en,
        Display::Zh | Display::JaZh => zh,
    }
}

/// いまの表示に合う文言を返す。固定文言は、日本語・英語・中国語の順に渡す。
pub fn tr(ja: &'static str, en: &'static str, zh: &'static str) -> &'static str {
    tr_for(display(), ja, en, zh)
}

/// 数や名前を埋め込む文言用。`f` は言語を受け取って文字列を作る。日中（テスト）では、日本語と中国語で作って併記する。
pub fn render(f: impl Fn(Lang) -> String) -> String {
    render_for(display(), f)
}

pub fn render_for(d: Display, f: impl Fn(Lang) -> String) -> String {
    match d {
        Display::Ja => f(Lang::Japanese),
        Display::En => f(Lang::English),
        Display::Zh | Display::JaZh => f(Lang::Chinese),
    }
}

#[cfg(test)]
mod display_tests {
    use super::*;

    #[test]
    fn codes_round_trip_and_unknown_falls_back_to_japanese() {
        for d in Display::ALL {
            assert_eq!(Display::from_code(d.code()), d);
        }
        assert_eq!(Display::from_code("zzz"), Display::Ja);
        assert_eq!(Display::from_code(""), Display::Ja);
    }

    #[test]
    fn as_ja_applies_only_to_the_test_display() {
        // 日中（テスト）だけ、日本語になる。English・中文では、そのままの言語（ホバーが日本語に固定される不具合の再発防止）。
        assert_eq!(with_display(Display::JaZh, || as_ja(|| display())), Display::Ja);
        assert_eq!(with_display(Display::En, || as_ja(|| display())), Display::En);
        assert_eq!(with_display(Display::Zh, || as_ja(|| display())), Display::Zh);
        assert_eq!(with_display(Display::Ja, || as_ja(|| display())), Display::Ja);
        // 終わったら、元に戻る。
        FORCE.with(|c| assert!(c.get().is_none()));
    }

    #[test]
    fn next_cycles_through_the_three_languages_and_skips_the_test_display() {
        let mut d = Display::Ja;
        let mut seen = vec![d];
        for _ in 0..3 {
            d = d.next();
            seen.push(d);
        }
        assert_eq!(seen, vec![Display::Ja, Display::En, Display::Zh, Display::Ja]);
        // 隠しモードから、ボタンを押すと日本語に戻る。
        assert_eq!(Display::JaZh.next(), Display::Ja);
    }

    #[test]
    fn tr_for_picks_by_display_and_the_test_display_shows_chinese() {
        assert_eq!(tr_for(Display::Ja, "日", "en", "中"), "日");
        assert_eq!(tr_for(Display::En, "日", "en", "中"), "en");
        assert_eq!(tr_for(Display::Zh, "日", "en", "中"), "中");
        assert_eq!(tr_for(Display::JaZh, "日", "en", "中"), "中");
    }

    #[test]
    fn render_for_builds_each_language_and_the_test_display_uses_chinese() {
        let f = |l: Lang| match l {
            Lang::Japanese => "3件".to_string(),
            Lang::English => "3 items".to_string(),
            Lang::Chinese => "3项".to_string(),
        };
        assert_eq!(render_for(Display::En, f), "3 items");
        assert_eq!(render_for(Display::JaZh, f), "3项");
    }
}

#[cfg(test)]
mod calendar_tests {
    use super::Lang;

    #[test]
    fn year_month_follows_language() {
        assert_eq!(Lang::Japanese.calendar_year_month(2026, 8), "2026年8月");
        assert_eq!(Lang::Chinese.calendar_year_month(2026, 8), "2026年8月");
        assert_eq!(Lang::English.calendar_year_month(2026, 8), "August 2026");
    }

    #[test]
    fn english_year_month_covers_boundaries_and_falls_back_out_of_range() {
        assert_eq!(Lang::English.calendar_year_month(2026, 1), "January 2026");
        assert_eq!(Lang::English.calendar_year_month(2026, 12), "December 2026");
        assert_eq!(Lang::English.calendar_year_month(2026, 0), "2026-00");
        assert_eq!(Lang::English.calendar_year_month(2026, 13), "2026-13");
    }

    #[test]
    fn weekdays_start_on_sunday_and_have_no_blank() {
        for lang in [Lang::Japanese, Lang::English, Lang::Chinese] {
            let days = lang.calendar_weekdays();
            assert!(days.iter().all(|d| !d.is_empty()));
        }
        assert_eq!(Lang::Japanese.calendar_weekdays()[0], "日");
        assert_eq!(Lang::English.calendar_weekdays()[0], "Su");
        assert_eq!(Lang::Chinese.calendar_weekdays()[6], "六");
    }
}

/// エクスプローラー上部のサムネイル状況ラベルに書き添える、ファイルID取得状況。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdGaugeText {
    /// 取得済み。
    Done,
    /// 取得中。`remaining` は50件刻みに切り上げた残り件数。
    Running { remaining: usize },
}

#[cfg(test)]
mod thumbnail_status_tests {
    use super::Lang;

    #[test]
    fn japanese_status_keeps_error_before_update_suffix() {
        assert_eq!(
            Lang::Japanese.thumbnail_status(77, 80, 3, true, None),
            "サムネイル 77/80 エラー 3 新形式に更新中",
        );
    }

    #[test]
    fn normal_status_has_no_extra_suffix() {
        assert_eq!(
            Lang::Japanese.thumbnail_status(80, 80, 0, false, None),
            "サムネイル 80/80",
        );
    }

    #[test]
    fn id_gauge_is_appended_at_the_far_right() {
        use super::IdGaugeText::{Done, Running};
        assert_eq!(
            Lang::Japanese.thumbnail_status(80, 80, 0, false, Some(Done)),
            "サムネイル 80/80（ID取得済）",
        );
        assert_eq!(
            Lang::Japanese.thumbnail_status(77, 80, 3, true, Some(Running { remaining: 50 })),
            "サムネイル 77/80 エラー 3 新形式に更新中（ID取得中/残り50件）",
        );
        assert_eq!(
            Lang::English.thumbnail_status(80, 80, 0, false, Some(Running { remaining: 100 })),
            "Thumbnails 80/80 (Fetching IDs / 100 left)",
        );
        assert_eq!(
            Lang::Chinese.thumbnail_status(80, 80, 0, false, Some(Done)),
            "缩略图 80/80（ID已获取）",
        );
    }
}

#[cfg(test)]
mod visit_line_tests {
    use super::Lang;

    #[test]
    fn zero_visits_reads_as_unvisited_in_every_language() {
        for lang in [Lang::Japanese, Lang::English, Lang::Chinese] {
            assert_eq!(lang.visit_count_line(0), lang.visit_unvisited());
            assert!(lang.visit_count_line(3).contains('3'));
        }
        assert_eq!(Lang::Japanese.visit_unvisited(), "未訪問");
    }
}
