/*
 * SPDX-FileCopyrightText: 2025 OpenLess Contributors
 *
 * SPDX-License-Identifier: LGPL-2.1-or-later
 *
 * 选区新鲜度探针：插件自己看一次合成器上的 PRIMARY 选区。
 *
 * ## 为什么必须有它
 *
 * fcitx5 的 clipboard addon 把 PRIMARY 文本缓存在自己的 `primary_` 里，而
 * `IClipboard` 的公共接口（`/usr/include/Fcitx5/Module/fcitx-module/clipboard/
 * clipboard_public.h`）只有 `primary()`/`setPrimary()`，**没有任何"选区变了"或
 * "这份缓存还有效吗"的通知**。更糟的是它的更新逻辑：
 * `waylandclipboard.cpp` 的 `DataOffer::receiveRealData()` 在 offer 既没有
 * `text/plain;charset=utf-8` 也没有 `text/plain` 时**直接 return**，回调不触发，
 * 于是 `setPrimary()` 不会被调用 —— 缓存里留着**上一次**的文本。
 *
 * 后果：用户先选中一段文字，再选中一张图片（或任何没有 text mime 的东西），
 * 此时 `IClipboard::primary()` 仍然返回那段旧文字，插件会把旧选区当成当前选区。
 *
 * ## 探针做了什么
 *
 * 用 `ext_data_control_device_v1`（KWin 6 提供；协议规定绑定 device 后立即补发
 * 一次 `primary_selection`，所以一次 roundtrip 就能拿到当前状态）读取**此刻**的
 * PRIMARY offer：
 *
 * - 拿到 mime 列表 → 能区分「没有 text mime（图片/文件/密码）」与「真的没有选区」，
 *   这正是 ② 需要的"失效"判据；
 * - 顺手把文本自己读出来（`receive` + 管道）→ 不依赖 fcitx5 缓存"过一会儿才跟上"
 *   的时序，拿到的就是当前选区。
 *
 * 探针不可用时（X11 会话、合成器没有 ext-data-control、合成器不支持 primary
 * selection、读数据失败）返回 `Unsupported`/`ReadFailed`，调用方退回旧行为
 * （fcitx5 缓存 + 应用自己报的 surrounding text），不会比现在更差。
 */
#ifndef OPENLESS_PRIMARY_SELECTION_H
#define OPENLESS_PRIMARY_SELECTION_H

#include <string>

namespace openless_selection {

enum class PrimarySelectionStatus {
    /// Probe unavailable (no Wayland, no `ext-data-control`, or unsupported).
    Unsupported,
    /// 合成器明确说当前没有 PRIMARY 选区（offer 为 NULL）。
    NoSelection,
    /// PRIMARY selection exists without a readable text MIME type.
    NoText,
    /// 有 text mime，但数据没能在超时内读完（来源应用卡住等）。
    ReadFailed,
    /// 读到了文本，`text` 即当前 PRIMARY 内容（可能为空字符串）。
    Text,
};

struct PrimarySelectionSnapshot {
    PrimarySelectionStatus status = PrimarySelectionStatus::Unsupported;
    std::string text;
    std::string detail;
};

struct SelectionSource {
    std::string text;
    const char *rule = "none";
};

/// Resolves the selection text from the compositor probe and surrounding text.
SelectionSource chooseSelectionSource(const PrimarySelectionSnapshot &primary,
                                      const std::string &surroundingSelectedText);

/// Reads the current compositor PRIMARY selection within `kPrimarySelectionReadTimeoutMs`.
PrimarySelectionSnapshot readPrimarySelection();

inline constexpr int kPrimarySelectionReadTimeoutMs = 150;

}

#endif
