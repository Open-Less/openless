/*
 * SPDX-FileCopyrightText: 2025 OpenLess Contributors
 *
 * SPDX-License-Identifier: LGPL-2.1-or-later
 *
 * Read the current compositor offer once. A cached PRIMARY text may
 * belong to an earlier selection if a new offer has no text MIME type.
 */
#ifndef OPENLESS_PRIMARY_SELECTION_H
#define OPENLESS_PRIMARY_SELECTION_H

#include <string>

namespace openless_selection {

/// 读一次 PRIMARY 的结果。
enum class PrimarySelectionStatus {
    /// No compositor or PRIMARY protocol is available. Never reuse stale text.
    Unsupported,
    /// 合成器明确说当前没有 PRIMARY 选区（offer 为 NULL）。
    NoSelection,
    /// 有 PRIMARY 选区，但没有可读的 text mime（图片、文件、密码管理器…）。
    /// 这是"当前选区不是文本"的确凿证据。
    NoText,
    /// 有 text mime，但数据没能在超时内读完（来源应用卡住等）。
    ReadFailed,
    /// 读到了文本，`text` 即当前 PRIMARY 内容（可能为空字符串）。
    Text,
};

struct PrimarySelectionSnapshot {
    PrimarySelectionStatus status = PrimarySelectionStatus::Unsupported;
    std::string text;
    /// 诊断用：mime 列表或失败原因。只进日志，不参与判断。
    std::string detail;
};

/// 读一次合成器上的当前 PRIMARY 选区。总耗时受
/// `kPrimarySelectionReadTimeoutMs` 约束（读取数据的等待上限）。
PrimarySelectionSnapshot readPrimarySelection();

/// 等待来源应用把选区数据写进管道的时间上限。参考 fcitx5 clipboard 模块用的 1s：
/// 这里更短，因为本函数跑在 DBus 方法里（会短暂占用 fcitx5 主循环），
/// 而超时的后果只是"这次拿不到选区"，不会损坏任何状态。
inline constexpr int kPrimarySelectionReadTimeoutMs = 150;

} // namespace openless_selection

#endif // OPENLESS_PRIMARY_SELECTION_H
