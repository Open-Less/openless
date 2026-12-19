/**
 * Outline glyphs for IME tools.
 *
 * Same idea as Android ImeIcons.tool: one stroke-only family drawn on a 24-unit
 * grid, shared by the expanded tool page, the pinned header slots and the
 * toolbar editor, so every tool shows a real icon instead of a text label and
 * the three surfaces cannot drift apart. Coordinates are path units on that
 * grid; ImeToolIcon measures the glyph, fits and centres it in the px-sized
 * Path.commands box (see scaleGlyphCommands).
 */
export function imeToolGlyph(id: string): string {
  if (id === 'layout' || id === 'inputMethods') {
    return 'M2 5 H22 V19 H2 Z M5.5 9 H7 M9.5 9 H11 M13.5 9 H15 M17.5 9 H19 M5.5 13 H7 M9.5 13 H11 M13.5 13 H15 M17.5 13 H19 M8 16 H16';
  }
  if (id === 'modes') {
    // hm-icons: 键盘切换改经纬网地球——与 system 同款经纬球(圆+经线椭圆
    // +赤道+双纬线),原键阵列方框在工具页/编辑器里与 layout/inputMethods
    // 长得一样分不出是“切换”。安卓 ImeIcons "system" 同网格同坐标
    // (ImeIcons.kt:69, RectF 8,3-16,21 / 线 3-21@12, 5-19@7,17)。
    return 'M3 12 A9 9 0 1 0 21 12 A9 9 0 1 0 3 12 Z M8 12 A4 9 0 1 0 16 12 A4 9 0 1 0 8 12 Z M3 12 H21 M5 7 H19 M5 17 H19';
  }
  if (id === 'kaomoji' || id === 'emoji') {
    return 'M3 12 A9 9 0 1 0 21 12 A9 9 0 1 0 3 12 Z M9 9.5 V10.8 M15 9.5 V10.8 M7.5 13.8 Q12 18 16.5 13.8';
  }
  if (id === 'clipboard') {
    return 'M5 4 H19 V22 H5 Z M9 2 H15 V6.5 H9 Z M9 11 H15 M9 15 H15';
  }
  if (id === 'close') {
    return 'M5 5 L19 19 M19 5 L5 19';
  }
  if (id === 'square') {
    return 'M7 7 H17 V17 H7 Z';
  }
  if (id === 'voice') {
    // Android ImeIcons.microphone: cradle arc with the two short side ticks
    // (line(cx±.30, cy-.06, cx±.30, cy)) flanking the arc endpoints.
    return 'M12 3.5 A2.8 2.8 0 0 1 14.8 6.3 V11.2 A2.8 2.8 0 0 1 9.2 11.2 V6.3 A2.8 2.8 0 0 1 12 3.5 Z M6.5 11.5 A5.5 5.5 0 0 0 17.5 11.5 M6.5 10.3 V11.5 M17.5 10.3 V11.5 M12 17.2 V21 M9 21 H15';
  }
  if (id === 'handwriting') {
    return 'M4 20 L7 14 L18 3 L21 6 L10 17 L4 20 Z M4 22 H21';
  }
  if (id === 'polish') {
    return 'M12 2 L14.5 9.5 L22 12 L14.5 14.5 L12 22 L9.5 14.5 L2 12 L9.5 9.5 Z';
  }
  if (id === 'translation') {
    return 'M3 5 H14 M8.5 2 V5 M12 5 Q11 12 3 16 M5 8 Q8 13 13 15 M14 21 L18 10 L22 21 M15.5 17 H20.5';
  }
  if (id === 'computer') {
    return 'M3 4 H21 V16 H3 Z M12 16 V20 M7 20 H17';
  }
  if (id === 'photo') {
    return 'M3 7 H7.5 L9.5 4 H14.5 L16.5 7 H21 V20 H3 Z M7.8 12.7 A4.2 4.2 0 1 0 16.2 12.7 A4.2 4.2 0 1 0 7.8 12.7 Z';
  }
  if (id === 'symbols') {
    return 'M9 3 L6 21 M18 3 L15 21 M3 9 H22 M2 15 H21';
  }
  if (id === 'numbers') {
    return 'M5 7 L8 4 V20 M13 7 Q13 1 20 3 Q22 6 20 9 L13 20 H22';
  }
  if (id === 'numberRow') {
    return 'M2 8 H22 V16 H2 Z M7.5 8 V16 M12 8 V16 M16.5 8 V16';
  }
  if (id === 'selectall') {
    return 'M3 8 V3 H8 M16 3 H21 V8 M21 16 V21 H16 M8 21 H3 V16 M7 12 L10.5 15.5 L17 9';
  }
  if (id === 'copy') {
    return 'M8 8 H20 V20 H8 Z M16 8 V4 H4 V16 H8';
  }
  if (id === 'paste') {
    return 'M6 4 H18 V22 H6 Z M9.5 2 H14.5 V6 H9.5 Z M12 10 V17 M9.5 14.5 L12 17.5 L14.5 14.5';
  }
  if (id === 'cut') {
    return 'M6 4 L16 18 M18 4 L8 18 M6 19.5 A2.4 2.4 0 1 0 10.8 19.5 A2.4 2.4 0 1 0 6 19.5 Z M13.2 19.5 A2.4 2.4 0 1 0 18 19.5 A2.4 2.4 0 1 0 13.2 19.5 Z';
  }
  if (id === 'sound') {
    return 'M3 9.5 H7 L11.5 5.5 V18.5 L7 14.5 H3 Z M15 8.5 A5 5 0 0 1 15 15.5 M17.5 6 A8 8 0 0 1 17.5 18';
  }
  if (id === 'customize') {
    return 'M3 6 H21 M3 12 H21 M3 18 H21 M6.2 4.5 A1.7 1.7 0 1 0 9.6 4.5 A1.7 1.7 0 1 0 6.2 4.5 Z M14.4 10.5 A1.7 1.7 0 1 0 17.8 10.5 A1.7 1.7 0 1 0 14.4 10.5 Z M7.2 16.5 A1.7 1.7 0 1 0 10.6 16.5 A1.7 1.7 0 1 0 7.2 16.5 Z';
  }
  if (id === 'settings') {
    return 'M7.5 12 A4.5 4.5 0 1 0 16.5 12 A4.5 4.5 0 1 0 7.5 12 Z M12 2 V5 M12 19 V22 M2 12 H5 M19 12 H22 M4.9 4.9 L7 7 M17 17 L19.1 19.1 M19.1 4.9 L17 7 M7 17 L4.9 19.1';
  }
  if (id === 'language') {
    // Android ImeIcons "language": circle around a letter A and an upright
    // bar (line 7,15-10,7 / 10,7-13,15 / 8,12-12,12 and line 16,8-16,16) —
    // distinct from the system globe instead of sharing one crude sphere.
    return 'M3 12 A9 9 0 1 0 21 12 A9 9 0 1 0 3 12 Z M7 15 L10 7 L13 15 M8 12 H12 M16 8 V16';
  }
  if (id === 'system') {
    // Android ImeIcons "system": globe completed with the meridian ellipse
    // (RectF 8,3-16,21), the equator and both latitude chords — the old
    // circle-plus-two-meridians sphere was the crude stub this replaces.
    return 'M3 12 A9 9 0 1 0 21 12 A9 9 0 1 0 3 12 Z M8 12 A4 9 0 1 0 16 12 A4 9 0 1 0 8 12 Z M3 12 H21 M5 7 H19 M5 17 H19';
  }
  if (id === 'floating') {
    return 'M2 7 H22 V21 H2 Z M8 3 H16 M12 1 V5 M6 12 H18 M7 16 H17';
  }
  if (id === 'onehand') {
    return 'M5 2 H19 V22 H5 Z M10 18 H14 M12 7 L8 11 H16 M8 11 L12 15 M16 11 L12 15';
  }
  if (id === 'resize') {
    return 'M6 6 H18 V18 H6 Z M2 8 V2 H8 M16 22 H22 V16';
  }
  if (id === 'erase') {
    return 'M2 12 L8 5 H22 V19 H8 Z M11 9 L17 15 M17 9 L11 15';
  }
  if (id === 'send') {
    // HM-R3: 发送箭头（纸飞机朝向右上）——翻译/润色/输入到电脑面板的
    // 右侧动作图标，不显示「上屏」文字。
    return 'M3.5 10.5 L20 3.5 L13.5 20 L10.5 13.5 Z M10.5 13.5 L20 3.5';
  }
  if (id === 'hide') {
    return 'M4 8 L12 16 L20 8';
  }
  // Neutral fallback: a rounded tool frame, never an empty cap.
  return 'M3 6 H21 V18 H3 Z M7 10 H17 M7 14 H13';
}
