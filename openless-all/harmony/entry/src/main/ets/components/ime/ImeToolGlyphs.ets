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
  if (id === 'standard' || id === 'layout' || id === 'modes' || id === 'inputMethods') {
    return 'M4 4 H20 Q22 4 22 6 V18 Q22 20 20 20 H4 Q2 20 2 18 V6 Q2 4 4 4 Z M6 9 H6.6 M10 9 H10.6 M14 9 H14.6 M18 9 H18.6 M8 12 H8.6 M12 12 H12.6 M16 12 H16.6 M6 15.5 H18';
  }
  if (id === 'split') {
    return 'M4 4 H20 Q22 4 22 6 V18 Q22 20 20 20 H4 Q2 20 2 18 V6 Q2 4 4 4 Z M5 10 H6 M8 10 H9 M15 10 H16 M18 10 H19 M5 13 H6 M8 13 H9 M15 13 H16 M18 13 H19 M5 16 H9 M15 16 H19';
  }
  if (id === 'kaomoji' || id === 'emoji') {
    return 'M12 2.5 A9.5 9.5 0 1 0 12 21.5 A9.5 9.5 0 1 0 12 2.5 Z M8.4 9 V10.3 M15.6 9 V10.3 M7.5 14 Q12 19.4 16.5 14';
  }
  if (id === 'clipboard') {
    return 'M8 4 H6 Q4 4 4 6 V20 Q4 22 6 22 H18 Q20 22 20 20 V6 Q20 4 18 4 H16 M9 2 H15 Q16 2 16 3 V6 H8 V3 Q8 2 9 2 Z M8 11 H16 M8 15 H14';
  }
  if (id === 'resizeReset') return 'M4 10 A8 8 0 1 1 6 18 M4 5 V10 H9';
  if (id === 'resizeMove') return 'M6 8 L12 2 L18 8 M6 16 L12 22 L18 16 M11 12 H13';
  if (id === 'resizeDone') return 'M3 12 L9 18 L21 6';
  if (id === 'close') {
    return 'M5 5 L19 19 M19 5 L5 19';
  }
  if (id === 'square') {
    return 'M7 7 H17 V17 H7 Z';
  }
  if (id === 'voice') {
    return 'M12 3.5 A2.8 2.8 0 0 1 14.8 6.3 V11.2 A2.8 2.8 0 0 1 9.2 11.2 V6.3 A2.8 2.8 0 0 1 12 3.5 Z M6.5 11.5 A5.5 5.5 0 0 0 17.5 11.5 M12 17.2 V21 M9 21 H15';
  }
  if (id === '拼音二十六键') {
    return 'M2 19 L7 5 L12 19 M4 14 H10 M15 10 H19 Q22 10 22 13 V19 H17 Q14 19 14 16.5 Q14 14 17 14 H22';
  }
  if (id === '拼音九键') {
    return 'M4 4 H7 V7 H4 Z M10.5 4 H13.5 V7 H10.5 Z M17 4 H20 V7 H17 Z M4 10.5 H7 V13.5 H4 Z M10.5 10.5 H13.5 V13.5 H10.5 Z M17 10.5 H20 V13.5 H17 Z M4 17 H7 V20 H4 Z M10.5 17 H13.5 V20 H10.5 Z M17 17 H20 V20 H17 Z';
  }
  if (id === '五笔键盘') {
    return 'M4 4 H20 M11 4 L8 20 M5 10 H17 V20 M2 20 H22';
  }
  if (id === '笔画键盘') {
    return 'M3 5 H11 M18 2 V10 M10 13 Q8 18 3 21 M14 13 Q17 18 21 21';
  }
  if (id === 'handwriting' || id === '手写') {
    return 'M4 20 L7 14 L18 3 L21 6 L10 17 L4 20 Z M4 22 H21';
  }
  if (id === 'polish') {
    return 'M3 20 L4.6 15.4 L16.5 3.5 Q18.5 1.5 20.5 3.5 Q22.5 5.5 20.5 7.5 L8.6 19.4 L3 21 Z M14.8 5.2 L18.8 9.2 M6 2 V8 M3 5 H9 M18.5 15.5 V21.5 M15.5 18.5 H21.5';
  }
  if (id === 'translation') {
    return 'M3 5.5 H13 M8 2.5 V5.5 M11.5 5.5 Q10.5 12 3 16 M5 8.5 Q7 12 11.5 14 M12 21 L16.6 10 L21.2 21 M13.4 17.5 H19.8 M19 2 V7 M16.5 4.5 H21.5';
  }
  if (id === 'computer') {
    return 'M4 4 H20 Q22 4 22 6 V15 Q22 17 20 17 H4 Q2 17 2 15 V6 Q2 4 4 4 Z M12 17 V21 M7 21 H17 M8 10.5 H16 M13 7.5 L16 10.5 L13 13.5';
  }
  if (id === 'photo') {
    return 'M3 8 V5 Q3 3 5 3 H8 M16 3 H19 Q21 3 21 5 V8 M21 16 V19 Q21 21 19 21 H16 M8 21 H5 Q3 21 3 19 V16 M7.5 17 L12 6.8 L16.5 17 M9 14 H15';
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
    return 'M2 6 H6 M10 6 H22 M8 4 A2 2 0 1 0 8 8 A2 2 0 1 0 8 4 Z M2 12 H14 M18 12 H22 M16 10 A2 2 0 1 0 16 14 A2 2 0 1 0 16 10 Z M2 18 H6 M10 18 H22 M8 16 A2 2 0 1 0 8 20 A2 2 0 1 0 8 16 Z';
  }
  if (id === 'quickTools') {
    return 'M12 5 Q13 9 17 7 Q15 11 19 12 Q15 13 17 17 Q13 15 12 19 Q11 15 7 17 Q9 13 5 12 Q9 11 7 7 Q11 9 12 5 Z ' +
      'M12 2 V2.5 M12 21.5 V22 M2 12 H2.5 M21.5 12 H22 M5 5 L5.3 5.3 M18.7 18.7 L19 19 M5 19 L5.3 18.7 M18.7 5.3 L19 5';
  }
  if (id === 'settings') {
    return 'M7.5 12 A4.5 4.5 0 1 0 16.5 12 A4.5 4.5 0 1 0 7.5 12 Z M12 2 V5 M12 19 V22 M2 12 H5 M19 12 H22 M4.9 4.9 L7 7 M17 17 L19.1 19.1 M19.1 4.9 L17 7 M7 17 L4.9 19.1';
  }
  if (id === 'language' || id === 'system') {
    return 'M3 12 A9 9 0 1 0 21 12 A9 9 0 1 0 3 12 Z M3 12 H21 M12 3 Q17 12 12 21 M12 3 Q7 12 12 21';
  }
  if (id === 'floating') {
    return 'M6 20 H4 Q2 20 2 18 V6 Q2 4 4 4 H19 Q21 4 21 6 V9 M9 12 H22 V21 H9 Z M12 15 H12.2 M15.5 15 H15.7 M19 15 H19.2 M12 18 H19';
  }
  if (id === 'onehand') {
    return 'M4 4 H20 Q22 4 22 6 V18 Q22 20 20 20 H4 Q2 20 2 18 V6 Q2 4 4 4 Z M5 9 H6 M9 9 H10 M13 9 H14 M5 12 H6 M9 12 H10 M13 12 H14 M5 15.5 H14';
  }
  if (id === 'handEdit') {
    return 'M5 2 H19 Q22 2 22 5 V19 Q22 22 19 22 H5 Q2 22 2 19 V5 Q2 2 5 2 Z M2 13 H11 V22 M11 13 L17 7 M12 7 H17 V12';
  }
  if (id === 'handLeft' || id === 'handRight') {
    const frame = 'M4 4 H20 Q22 4 22 6 V18 Q22 20 20 20 H4 Q2 20 2 18 V6 Q2 4 4 4 Z ';
    return frame + (id === 'handRight' ? 'M5 9 L8 12 L5 15 M11 9 H12 M15 9 H16 M11 12 H12 M15 12 H16 M11 15 H19' :
      'M19 9 L16 12 L19 15 M8 9 H9 M12 9 H13 M8 12 H9 M12 12 H13 M5 15 H13');
  }
  if (id === 'floatRestore') {
    return 'M3 11 V4 Q3 3 4 3 H11 M13 21 H20 Q21 21 21 20 V13';
  }
  if (id === 'handFull') {
    return 'M3 10 V3 H10 M3 3 L10 10 M14 14 L21 21 M14 21 H21 V14';
  }
  if (id === 'resize') {
    return 'M4 10 V4 H10 M4 4 L10 10 M20 14 V20 H14 M20 20 L14 14 M4 15 V18 Q4 20 6 20 H9 M15 4 H18 Q20 4 20 6 V9';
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
