# OpenLess Product Quality Rubric & Personal Design Taste Specification

> Distilled from Phase 00 alignment (32/32 confirmed decisions), existing OpenLess architecture (`feat/webdav-e2ee-cloud-sync` / PR #1738), and full audit of `vibedesign.tips/zh/` (Tips 001–036).
> **Scope**: Desktop GPUI app (`openless-ui` / `openless-desktop` / macOS, Windows, Linux). Mobile UI out of scope.

---

## 1. Core Aesthetic & Hard Prohibitions

- **Visual DNA**: Clean, modern, restrained **Flat Design** with native desktop craft.
- **Strictly Forbidden**:
  - 3D skeuomorphic buttons / glossy bevels / Web 2.0 highlights (reject Tip 001).
  - Decorative gimmicks: ASCII/Dither overlays (003), book-flip cards (006), shockwave glow (013), 3D holo cards (018), ring cards (021), glowing wave bento borders (034), heavy multi-layer liquid glass across main UI (010), fire/shatter/tear delete animations (014).
  - Collapsible or auto-shrinking sidebar (sidebar stays **fixed**).
  - Exposing raw protocol/crypto/WebDAV internals (ECC, X-Wing, ETag, tenant URLs, protocol names) in default user-facing surfaces.
  - Modifying user's clean `beta` checkout, `/Applications/OpenLess.app`, or writing test data to production `apic.openless.top`.

---

## 2. Layout, Sidebar & Visual Hierarchy

| Dimension | Locked Standard | Verification Check |
|---|---|---|
| **Sidebar Style (Q1)** | **Divided (分割式)**: fixed-width left sidebar with subtle tinted surface + 1px hairline border + flat main content plane. Never collapses. | Same visual plane; zero extra inset frame wasting horizontal space. |
| **Sidebar Active State (Q2)** | Soft neutral fill pill + primary ink text; **font weight stays identical** between idle and active. Group expansion state persists. | Zero horizontal text jitter when switching tabs. |
| **Notification Bell (Q3, #14)** | **0 unread**: muted gray **hollow SVG bell** only (subtle hover surface, no blue circle). **>0 unread**: icon darkens to primary ink + **blue numeric badge** top-right (`9+` when >9). | No solid blue circle backdrop; no red badge. |
| **Separation Hierarchy (Q4)** | **Minimum-needed separation (够用即止)**: whitespace first (group gap ~2× item gap), 1px faint hairlines between sibling rows, tinted fill only for cohesive blocks. **Zero redundant outer borders or card-in-card clutter.** | Audit every settings/detail screen for double borders or boxed-row clutter. |
| **Information Density (Q5)** | Comfortable standard density on daily pages; **dedicated dense adaptive Bento layout** on dashboards (Usage Overview). | Daily pages breathe; Usage Overview fits on one screen without vertical scroll at standard desktop sizes (≥ 1000×700). |
| **Corners & Squircle (Q6)** ★ | Strict **concentric radii** (`inner = outer - padding`, min `4px`, 4px grid) **PLUS** continuous-curvature **Squircle (`superellipse`)** rendered via GPUI shader/path on large-radius surfaces (dialogs, primary cards, floating capsule, overlays). | Zero mismatched nested corner gaps; visibly smooth continuous curvature on large rounded surfaces, with clean fallback & 60fps+ pacing. |
| **Narrow Multi-Column (Q25)** | Fixed sidebar stays put; when main pane narrows below comfortable split threshold, List + Detail views (History, Styles, Channels, etc.) switch to **single-column push detail** with a clear Back header, restoring split automatically when widened. | No squished vertical text columns at minimum window width. |

---

## 3. Numbers, Typography & Overflow

| Dimension | Locked Standard | Verification Check |
|---|---|---|
| **Animated Numbers (Q8)** ★ | **Odometer (逐位滚动)** for stat/token/usage/cache-rate transitions: only changed digits roll (up on increase, down on decrease, cascading right-to-left); units/separators stay stationary; tabular numerals. High-frequency (>1Hz) live timers (e.g. recording timer) do **not** animate—only lock width. | Changing 7d/30d or category filters rolls changed digits cleanly with zero adjacent text jitter; respects Reduce Motion. |
| **Unit / Scale Change (Q9)** | When format or unit shifts (e.g., `980 → 1.2K`, `59s → 1m`), switch via **gentle cross-fade + smooth container width transition** rather than chaotic digit rolling. | Adjacent labels glide smoothly without popping. |
| **Typography Rules (Q10)** | Global `tabular-nums` for dynamic numbers; `nowrap` on all buttons; balanced/orphan-resistant headings; never hard-truncate critical metrics (use compact notation + exact value in hover tooltip). | Zero wrapping buttons; zero jittering numbers; zero silently clipped KPI values. |
| **Smart Overflow (Q24)** | Paths & long model IDs use **middle truncation** preserving tail identity; recovery keys & API keys preserve **head + tail** (copy always yields full raw string); hover tooltip appears **only when truly truncated**; narrow toolbars progressively hide secondary tags/badges before squeezing buttons. | Copy always copies full value; non-truncated labels never show redundant tooltips. |

---

## 4. Motion, Continuity, Streaming & Loading

| Dimension | Locked Standard | Verification Check |
|---|---|---|
| **Global Motion Feel (Q11)** | **Crisp restrained, non-bouncy**: Strong Ease-out enter (`150–220ms`), crisp Ease-in exit (`100–140ms`), zero overshoot/bounce. Respect OS Reduce Motion. | Snappy, decisive, zero sluggishness or spring wobble. |
| **UI Continuity (Q12)** | Menus/popovers expand from trigger origin and retract cleanly; opening detail keeps source row anchored/selected. | Never pops randomly from screen center. |
| **Streaming Text (Q13)** | Gentle rhythm smoothing buffer + quick in-place **Fade (`~120ms`)** on arriving words/tokens in live transcript / AI streaming views. | Smooth visual flow without harsh chunk jumps or noticeable lag. |
| **Item Deletion (Q14)** | Quick fade-out + smooth height collapse of remaining list items + Undo Toast where reversible. Zero gimmick effects. | Clear spatial continuity when removing entries. |
| **Loading States (Q15, #10)** | **Strict duration/structure rules**: `<150ms` & mic start **never flash a spinner**; short actions morph/spin in-place with locked button width; known page layouts show height-matched subtle Skeleton; long measurable operations show real progress; lightweight toggles update optimistically with rollback on error. | Zero meaningless capsule spinner on voice start; zero layout jumps during load. |
| **Voice/AI Processing Visual (Q16)** ★ | **Preserve OpenLess's existing capsule/voice processing visual animations!** Do not replace with Tip 031 mathematical curves. Focus purely on startup latency, smoothness, and frame pacing. | Existing beloved capsule aesthetics remain intact and buttery smooth. |
| **Empty States (Q17)** | Space-tiered: Page-level (minimal wireframe or quiet duotone icon + title + concise hint + max 1 primary & 1 secondary CTA), Card-level (mini single-row), Menu/List-level (single clean text line). | Proportional to container; never bloated inside cards. |

---

## 5. Controls, Overlays, Feedback & Scrollbars

| Dimension | Locked Standard | Verification Check |
|---|---|---|
| **Control Affordance (Q18)** | Instant-apply setting = `Switch` (no Save button); form-submitted boolean = `Checkbox`; 2–5 short fixed options = `Segmented Control`; dynamic/many/long options = `Select` (auto-search when >8 items); actions = `Dropdown Menu` (trigger text stays static). | Zero semantic mismatches across all settings and dialogs. |
| **Dropdown Menus (Q19, #15)** | **Right-aligned by default**, `min-width = trigger width`, allowed to expand leftward up to a sane max-width for long labels while maintaining right-edge alignment; collision-aware vertical flip & max-height scroll; ellipsis + hover tooltip for extreme overflow. | Consistent alignment & viewport avoidance across every dropdown in app. |
| **Overlay Hierarchy (Q20)** | Pure text = `Tooltip`; interactive mini-panel = `Popover`; undoable action = immediate + Undo `Toast`; irreversible small delete (single history/vocab/channel item) = anchored **`Popconfirm`**; destructive/bulk/vault reset = modal **`Dialog`** with explicit verb button (never vague "确定"). | Low-friction daily deletes; high-clarity guardrails on irreversible global actions. |
| **Toast vs Notification (Q21)** | User-triggered immediate outcome = ephemeral **`Toast`** (3–4s auto-dismiss); system/background events (permission lost, sync conflict, update, background error) = persistent **`Notification`** inbox with blue unread count badge. | Toast never clogs inbox; critical system alerts never vanish unread. |
| **Hover Timing (Q22)** | ~350ms initial tooltip warmup delay (zero drive-by flicker); 0ms instant switch within same hover group; safe triangle + delays for nested menus. | Moving cursor quickly across sidebar/toolbar triggers zero flicker. |
| **Scrollbars (Q23)** ★ | **Ultra-thin overlay scrollbar (`4px` resting, `5px` hover)**, faint low-contrast thumb, **zero layout width**, follows OS show/hide logic (0.8s fade-out after trackpad scroll; always shown when OS/mouse requests), subtle top/bottom edge fade cue (auto-hides at scroll bounds), **PLUS a user setting in Settings -> Appearance to configure scrollbar visibility** (e.g., 跟随系统 / 滚动时显示 / 隐藏). | Unobtrusive 4–5px thumb, never shifts layout width, user-configurable in Appearance settings. |

---

## 6. Phase 01 Product-Specific Acceptance Criteria

1. **#1 (P0) Insertion Confirmation**: Real insertion success must accurately reflect as confirmed in History; eliminate false "插入未确认" when text actually lands in target apps while never masking genuine insertion failures.
2. **#2 (P1) Mic First-Start Authorization**: First recording attempt actively triggers/guides OS microphone authorization cleanly with zero dead-ends.
3. **#3 (P1) Collision-Aware Permission Guide**: Floating permission guide dynamically reads System Settings window bounds, system dialog bounds, and screen `visibleFrame` to dodge overlap and stay cleanly on-screen.
4. **#4/#5/#6/#7 (P1) Cloud Sync Onboarding, Encapsulation, Recovery Key & Key Loss Reset**: Coherent 3-step guided onboarding (Official GitHub Sync primary, Custom WebDAV secondary); ECC/WebDAV/protocol internals hidden behind collapsible "高级详情"; prominent Copy button + confirmation feedback + save guide + acknowledgment gate on Recovery Key; explicit "忘记密码 / 丢失恢复密钥" flow clearly explaining data impact (**local data 100% preserved**, old cloud vault reset/deleted, other devices re-pair) with strong confirmation.
5. **#8 (P1) AI Channel Config**: Minimal default 4 fields (Provider, API Key, Model, Test Connection) + collapsible Advanced Settings (Base URL auto-shown for custom/proxy providers) + direct links to OpenLess Setup Guide & selected Provider's official docs/console.
6. **#9 (P1) Mic Settings & Live Waveform**: Unified Standard/Smart Mic mode selector + real-time audio waveform bars visible directly in mic settings / device list when open, cleanly releasing mic capture on exit.
7. **#10 (P1) Voice Startup Performance**: Profile & optimize mic start, ASR connection, and capsule reveal critical path; zero meaningless spinner; instant capsule expansion and record-ready state with measured before/after metrics.
8. **#11/#12/#13 (P2) Usage Overview Dashboard**: Adaptive fixed single-screen Bento layout (deduplicated KPI row + side-by-side Daily chart & Cache detail card); category filter right-aligned with matching segmented/select style; real cache read/write/hit-rate ledger data verified end-to-end.
9. **#14 (P2) Notification Bell**: Hollow SVG bell when 0 unread; primary ink + blue numeric badge (`9+`) when >0 unread.
10. **#15 (P2) Unified Dropdowns**: Right-aligned by default, min-width = trigger, expand left up to max-width, collision-aware flip & scroll.
11. **#16 (P2) Permissions Management**: Granted permissions show calm green `✓ 已开启` pill + subtle secondary `系统设置 ↗` ghost link; ungranted show primary `去授权` CTA.
