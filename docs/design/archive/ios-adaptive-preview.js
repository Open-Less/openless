// Portrait content is shared by all iOS artboards. Resizing only changes layout.
const iosPortrait = (() => {
  const state = BLANK_STATE;
  const titles = {
    speechMethod: '语音识别', keyboardPrefs: '键盘', typingPrefs: '默认打字布局',
    appearance: '界面语言与外观', developer: '开发者模式', help: '帮助中心',
    privacy: '数据与认证', license: '开源许可', account: '账户与同步',
    installation: '添加键盘', keyboardTrial: '试用键盘', releaseNotes: '版本说明'
  };
  const sources = { all: '所有', learned: '自动添加', manual: '手动添加' };
  const examples = { words: state.vocabItems, history: state.historyEntries };
  const personal = { words: [], history: [] };
  const dictionaries = [{ name: '默认词典', words: personal.words }];
  let current = dictionaries[0];
  let query = '';
  const selectedStyles = new Set();
  state.vocabItems = personal.words;
  state.historyEntries = personal.history;
  state.historyShowPending = false;
  state.samples = false;
  state.loggedIn = false;
  state.accountSyncState = 'off';
  state.speechEngine = 'apple';
  state.speechModelReady = false;
  state.speechLocale = '中英混合自动识别';
  state.outputScript = '简体中文';
  state.captureChoice = '自动';
  state.pipAuto = true;
  state.noiseReduction = false;
  state.uiThemeMode = 'system';
  state.stylesItems = [
    { id: 'raw', name: '原文', version: '1.0.0', desc: '保留原始转写', removable: false },
    { id: 'clean', name: '轻度润色', version: '3.1.0', desc: '保留原意，修正口误与标点' },
    { id: 'build', name: '专为构建而生', version: '2.1.0', author: '@appergb', desc: '整理开发需求与技术说明' },
    { id: 'note', name: '清晰结构', version: '5.1.0', desc: '将长段口述整理为条理分明的要点' },
    { id: 'formal', name: '正式表达', version: '4.1.0', desc: '使用清晰、正式的书面表达' }
  ];
  state.activeStyle = 'note';
  state.vocabSelected.clear();
  state.kbVoicePos = '顶部工具栏';
  state.kbSpace = '移动光标';
  state.feedback = '标准';
  state.capitalization = state.punctuation = state.correction = true;
  state.fuzzy = false;
  DESIGN_SPEC.copy.home.slides[1] = { title: '风格与翻译', sub: '多风格智能润色与实时语言切换' };
  DESIGN_SPEC.copy.home.slides[2] = { title: '账户与同步', sub: '端到端加密安全跨设备同步' };

  function canSample() {
    return !state.sheet && !state.menuOpen &&
      !state.contextBar && !state.historySelectMode && !state.liftedContext &&
      (state.subpage === 'history' || (current === dictionaries[0] && state.tab === 'vocab' && !state.subpage));
  }

  function setSamples(enabled) {
    if (!canSample() || state.samples === enabled) return;
    const previous = state.samples ? examples : personal;
    previous.words = current === dictionaries[0] ? state.vocabItems : dictionaries[0].words;
    previous.history = state.historyEntries;
    const next = enabled ? examples : personal;
    dictionaries[0].words = next.words;
    if (current === dictionaries[0]) state.vocabItems = next.words;
    state.historyEntries = next.history;
    state.samples = enabled;
    state.undoPayload = null;
    state.historyFilter = 'all';
    state.historySearch = state.searchText = '';
    state.historySelected.clear();
    state.historyClearedAll = false;
    state.searchFocused = false;
    if (current === dictionaries[0]) resetWordFilter();
    updateInteractivePhone();
  }

  function emptyState(icon, title, subtitle, action = '') {
    return `<div class="ios-empty">${ic(icon, 28)}<strong>${title}</strong><p>${subtitle}</p>${action}</div>`;
  }

  function leaveSelection() {
    selectedStyles.clear();
    state.stylesEditing = false;
    state.vocabSelected.clear();
  }

  function header(title, controls) {
    return `<div class="nav2-sticky-nav" data-nav2-sticky-nav="1">
      <span style="width:44px"></span><span class="ios-nav-title">${escHTML(title)}</span>
      <div class="nav2-tb-group">${controls}</div></div>`;
  }

  function selectDictionary(group) {
    current.words = state.vocabItems;
    current = group;
    state.vocabItems = group.words;
    resetWordFilter();
    state.vocabSelected.clear();
    state.undoPayload = null;
    updateInteractivePhone();
  }

  function resetWordFilter() {
    state.vocabFilter = 'all';
    query = '';
  }

  function editDictionary(group) {
    const panel = document.createElement('dialog');
    panel.className = 'dictionary-editor';
    panel.innerHTML = `<form>
      <div class="flex-between"><button type="button" class="link-btn">取消</button>
      <strong>${group ? '编辑词典' : '新建词典'}</strong><button class="link-btn">保存</button></div>
      <label>词典名称<input required maxlength="36" name="group" autofocus></label>
      <label>词条<textarea name="phrases" rows="7" placeholder="每行一个词条"></textarea></label>
      <span class="tiny" role="alert"></span></form>`;
    document.body.append(panel);
    const form = panel.querySelector('form');
    form.elements.group.value = group?.name || '';
    form.elements.phrases.value = group ? state.vocabItems.map(item => item.phrase).join('\n') : '';
    form.querySelector('[type=button]').onclick = () => panel.close();
    panel.onclose = () => panel.remove();
    form.onsubmit = event => {
      event.preventDefault();
      const name = form.elements.group.value.trim();
      if (!name || dictionaries.some(item => item !== group && item.name.toLowerCase() === name.toLowerCase())) {
        panel.querySelector('[role=alert]').textContent = name ? '词典名称已存在' : '请输入词典名称';
        return;
      }
      const words = new Map();
      for (const line of form.elements.phrases.value.split('\n')) {
        const phrase = line.trim();
        if (!phrase || words.has(phrase.toLowerCase())) continue;
        words.set(phrase.toLowerCase(), { id: `group-${words.size}`, phrase, enabled: true, src: 'manual' });
      }
      const next = { name, words: [...words.values()] };
      if (group) dictionaries[dictionaries.indexOf(group)] = next;
      else dictionaries.push(next);
      panel.close();
      selectDictionary(next);
    };
    panel.showModal();
  }

  function wordMenu(actions) {
    const item = (text, action, symbol, danger = false) => `<button class="nav2-floating-item ${danger ? 'danger' : ''}" data-dictionary="${action}">${escHTML(text)}${ic(symbol, 18)}</button>`;
    const picker = (title, kind, choices) => `<label class="nav2-floating-item ios-picker">${title}
      <select aria-label="${title}" data-picker="${kind}">${choices.map(([key, label, selected]) =>
        `<option value="${key}" ${selected ? 'selected' : ''}>${escHTML(label)}</option>`).join('')}</select></label>`;
    const groups = picker('切换词典', 'group', dictionaries.map((group, index) => [index, group.name, current === group]));
    const create = item('新建词典', 'new', 'plus');
    if (current !== dictionaries[0]) return groups + create + item('编辑词典', 'edit', 'pencil') +
      `<button class="nav2-floating-item" data-nav2-sync-vocab>同步至键盘${ic('refresh', 18)}</button>` + item('删除词典', 'remove', 'trash', true);
    const filters = picker('来源', 'source', Object.entries(sources).map(([id, text]) => [id, text, state.vocabFilter === id]));
    return groups + create + filters + '<div class="nav2-floating-sep"></div>' + actions;
  }

  function bindWordMenu(scope, { closeCornerMenuSmooth, openConfirmDialog }) {
    scope.querySelectorAll('[data-picker]').forEach(picker => {
      picker.onchange = () => closeCornerMenuSmooth(() => {
        if (picker.dataset.picker === 'group') selectDictionary(dictionaries[Number(picker.value)]);
        else {
          state.vocabFilter = picker.value;
          updateInteractivePhone();
        }
      });
    });
    scope.querySelectorAll('[data-dictionary]').forEach(button => {
      button.onclick = () => closeCornerMenuSmooth(() => {
        const action = button.dataset.dictionary;
        if (action === 'new') return editDictionary(null);
        if (action === 'edit') return editDictionary(current);
        openConfirmDialog({ title: '删除词典？', message: `将删除「${current.name}」，此操作不可撤销。`, confirmLabel: '删除',
          onConfirm() {
            dictionaries.splice(dictionaries.indexOf(current), 1);
            selectDictionary(dictionaries[0]);
          } });
      });
    });
  }

  function visibleWords() {
    const search = query.trim().toLowerCase();
    return state.vocabItems.filter(word => (state.vocabFilter === 'all' || word.src === state.vocabFilter) && word.phrase.toLowerCase().includes(search));
  }

  function vocabulary() {
    const isDefault = current === dictionaries[0];
    const selection = state.contextBar;
    const title = selection ? '选择词条' : (isDefault ? '词典' : current.name);
    const menu = selection ? '<button class="link-btn" data-nav2-exit-ctx>完成</button>' :
      `<button class="nav2-tb-btn" data-nav2-corner="vocab" aria-label="打开词条管理菜单">${ic('more', 19)}</button>`;
    const words = state.vocabItems.map(word => {
      const selected = state.vocabSelected.has(word.id);
      const status = isDefault ? `<span class="word-status">${word.enabled ? '已启用' : '已停用'}</span>` :
        `<button class="ios-remove-word" data-remove-word="${word.id}" aria-label="删除词条">${ic('trash', 16)}</button>`;
      return `<div class="nav2-vocab-row ${word.enabled ? '' : 'disabled-word'}" data-flip-id="vocab-${word.id}" data-nav2-vocab-drag-row="${word.id}" ${isDefault ? `data-nav2-vocab-edit-row="${word.id}"` : ''}>
        <span class="sel-left-check ${selected ? 'checked' : ''}" data-vocab-check="${word.id}">${selected ? ic('check', 13) : ''}</span>
        <div class="word-card"><div><span class="nav2-vocab-phrase">${escHTML(word.phrase)}</span>
          ${isDefault && word.src === 'learned' ? '<span class="nav2-hist-style">自动添加</span>' : ''}
          ${isDefault && word.count ? `<div class="tiny muted">使用次数 ${word.count}</div>` : ''}</div>${status}</div>
      </div>`;
    }).join('');
    return `${header(title, menu)}
      <div class="word-search">${ic('search', 16)}<input type="search" aria-label="搜索词条" placeholder="搜索词条" value="${escHTML(query)}"></div>
      <div class="nav2-scroll" data-nav2-scroll-host="1">
        <div class="nav2-vocab-card ${selection ? 'selecting is-selecting is-selecting-ready' : ''}" data-nav2-drag-list="1">${words}</div>
        <div class="empty-words" hidden>${emptyState('book', '还没有词条', '', '<button data-nav2-open-vocab-add>添加词条</button>')}</div>
      </div>`;
  }

  function bindWords(phone, { attachLongPress, setVocabSelectModeInPlace, syncVocabSelectBar, openConfirmDialog }) {
    const field = phone.querySelector('.word-search input');
    const rows = phone.querySelectorAll('[data-nav2-vocab-drag-row]');
    const empty = phone.querySelector('.empty-words');
    function applyQuery() {
      query = field.value;
      const ids = new Set(visibleWords().map(item => item.id));
      for (const row of rows) row.hidden = !ids.has(row.dataset.nav2VocabDragRow);
      empty.hidden = ids.size > 0;
      const filtered = Boolean(query.trim()) || state.vocabFilter !== 'all';
      empty.querySelector('strong').textContent = filtered ? '没有匹配的词条' : '还没有词条';
      empty.querySelector('p').textContent = filtered ? '试试其他来源或搜索词。' : '点击加号，添加常用人名或术语。';
      empty.querySelector('button').hidden = filtered;
      phone.querySelector('.nav2-root-body .nav2-scroll').scrollTop = 0;
      if (state.contextBar) syncVocabSelectBar();
    }
    field.oninput = applyQuery;
    applyQuery();
    for (const row of rows) {
      const id = row.dataset.nav2VocabDragRow;
      if (current === dictionaries[0]) {
        attachLongPress(row, () => {
          if (state.contextBar) return;
          setVocabSelectModeInPlace(true);
          state.vocabSelected.add(id);
          const check = row.querySelector('.sel-left-check');
          check.classList.add('checked');
          check.innerHTML = ic('check', 13);
          syncVocabSelectBar();
        });
      } else {
        row.querySelector('[data-remove-word]').onclick = () => openConfirmDialog({
          title: '删除词条？', message: `将从「${current.name}」中移除这条词条。`, confirmLabel: '删除词条',
          onConfirm() {
            state.vocabItems = state.vocabItems.filter(item => item.id !== id);
            updateInteractivePhone();
          }
        });
      }
    }
  }

  function styles() {
    const controls = state.stylesEditing ? '<button class="link-btn" data-select-styles>完成</button>' :
      `<button class="nav2-tb-btn" aria-label="选择风格" data-select-styles>${ic('checkCircle', 19)}</button>
       <button class="nav2-tb-btn" aria-label="风格市场" data-nav2-sub="market">${ic('grid', 18)}</button>`;
    const cards = state.stylesItems.map(style => {
      const active = state.activeStyle === style.id;
      const selectable = style.removable !== false;
      const metadata = [style.version || '1.0.0', style.author].filter(Boolean).join(' · ');
      return `<div class="style-card ${active ? 'active' : ''}" data-nav2-peel-card="style-${style.id}" data-nav2-longpress-style="${style.id}">
        ${state.stylesEditing ? `<button class="style-check" aria-pressed="false" aria-label="选择${escHTML(style.name)}" ${selectable ? '' : 'disabled'}>${ic('check', 14)}</button>` : ''}
        <div class="icon-tile lg">${ic(style.id === 'raw' ? 'doc' : 'sparkles', 18)}</div>
        <div data-nav2-open-style="${style.id}"><div class="style-card-title">${escHTML(style.name)}</div><div class="tiny muted">${escHTML(metadata)}</div></div>
        ${state.stylesEditing ? '' : `<button class="fixed-action-pill ${active ? 'selected' : ''}" data-nav2-use-style="${style.id}">${active ? '当前风格' : '使用'}</button>`}
      </div>`;
    }).join('');
    return `${header(state.stylesEditing ? '选择风格' : '风格', controls)}
      <div class="nav2-scroll" data-nav2-scroll-host="1" data-nav2-styles-list="1">${cards}</div>
      ${state.stylesEditing ? `<div class="nav2-photos-bar"><span class="nav2-photos-pill">选择风格</span><button class="nav2-photos-circle danger" disabled data-delete-styles aria-label="删除所选风格">${ic('trash', 19)}</button></div>` : ''}`;
  }

  function bindStyleSelection(root) {
    root.querySelector('[data-select-styles]').onclick = () => {
      state.stylesEditing = !state.stylesEditing;
      selectedStyles.clear();
      updateInteractivePhone();
    };
    if (!state.stylesEditing) return;
    const remove = root.querySelector('[data-delete-styles]');
    for (const card of root.querySelectorAll('[data-nav2-longpress-style]')) {
      const check = card.querySelector('.style-check');
      card.addEventListener('click', event => {
        event.stopPropagation();
        if (check.disabled) return;
        const id = card.dataset.nav2LongpressStyle;
        if (selectedStyles.has(id)) selectedStyles.delete(id);
        else selectedStyles.add(id);
        check.setAttribute('aria-pressed', selectedStyles.has(id));
        remove.disabled = !selectedStyles.size;
        root.querySelector('.nav2-photos-pill').textContent = selectedStyles.size ? `已选 ${selectedStyles.size} 项` : '选择风格';
      }, true);
    }
    remove.onclick = () => window._nav2PhoneApi.openConfirmDialog({ title: '删除所选风格？',
      message: `将移除 ${selectedStyles.size} 个风格。`, confirmLabel: '删除', onConfirm() {
        const previous = state.stylesItems;
        const active = state.activeStyle;
        state.stylesItems = previous.filter(item => !selectedStyles.has(item.id));
        if (selectedStyles.has(active)) state.activeStyle = 'raw';
        leaveSelection();
        updateInteractivePhone();
        showNav2Undo('已删除风格', () => { state.stylesItems = previous; state.activeStyle = active; });
      } });
  }

  function settings(queryText) {
    const engines = { sensevoice: 'SenseVoice', apple: '系统语音', custom: '自定义 API' };
    const themes = { system: '跟随系统', dark: '深色', light: '浅色' };
    const groups = [
      ['input', '输入与文字', [
        ['speechMethod', 'waveform', engines[state.speechEngine], '语音设置 voice 麦克风'],
        ['keyboardPrefs', 'keyboard', `${state.kbHeight}%`, '键盘设置 keyboard 高度 震动'],
        ['typingPrefs', 'sliders', state.typingLayout, '拼音 英文 typing']
      ]],
      ['general', '界面语言与外观', [
        ['appearance', 'brush', themes[state.uiThemeMode], '主题 颜色 language'],
        ['developer', 'braces', state.devPipeline === 'multimodal' ? '全模态' : '传统处理', 'api 模型 处理']
      ]],
      ['about', '关于', [['help', 'help', '', '引导 help'], ['privacy', 'shield', '', '隐私 privacy'], ['license', 'doc', '', 'license']]]
    ];
    const matches = value => value.toLowerCase().includes(queryText);
    const account = matches('账户与同步 github 登录 云同步 appergb') ? `<div class="group-list" data-flip-id="set-account">
      <div class="list-row account-hero-row clickable" data-nav2-sub="account"><div class="row-left">
      ${state.loggedIn ? gitOrbitAvatarSVG(60) : `<span class="ios-avatar">${ic('person', 30)}</span>`}<div><strong>${state.loggedIn ? 'appergb' : titles.account}</strong>
      <div class="footnote muted">${state.loggedIn ? (state.accountSyncState === 'enabled' ? '已启用 · 端到端加密同步' : '同步未启用') : '账号登录与云同步状态'}</div></div></div>${iosChevR()}</div></div>` : '';
    const sections = groups.map(([id, title, entries]) => {
      const rows = entries.filter(([route,, value, keywords]) => matches(`${titles[route]} ${value} ${keywords}`));
      if (!rows.length) return '';
      return `<div class="inset-group" data-flip-id="set-grp-${id}"><div class="group-header">${title}</div><div class="group-list">
        ${rows.map(([route, icon, value]) => `<div class="list-row clickable" data-flip-id="set-${route}" data-nav2-sub="${route}">
          <div class="row-left"><span class="ios-row-icon">${ic(icon, 22)}</span><span>${titles[route]}</span></div>
          <div class="row-right">${value ? `<span>${escHTML(value)}</span>` : ''}${iosChevR()}</div></div>`).join('')}
      </div></div>`;
    }).join('');
    if (!account && !sections) return renderEmptyState({kind: 'no-results', title: '没有匹配的设置项', desc: '试试其他搜索词。'});
    return account + sections + (queryText ? '' : '<div class="tiny muted" data-numeric>OpenLess 1.0.0 (29)</div>');
  }

  function picker(label, key, choices) {
    return `<label class="list-row ios-picker">${label}<select aria-label="${label}" data-preference="${key}">
      ${choices.map(choice => `<option ${choice === state[key] ? 'selected' : ''}>${choice}</option>`).join('')}</select></label>`;
  }
  function feedback() {
    return `<div class="inset-group"><div class="group-header">反馈</div><div class="group-list">
      ${picker('震动强度', 'feedback', ['关闭', '轻柔', '标准', '强劲'])}</div></div>`;
  }
  function toggle(key, title) {
    return `<div class="list-row plain-sep">${title}<button class="nav2-switch ${state[key] ? 'on' : ''}" aria-label="${title}" aria-pressed="${state[key]}" data-nav2-toggle="${key}"></button></div>`;
  }
  function voice() {
    const local = state.speechEngine === 'sensevoice';
    const ready = local ? state.speechModelReady : state.appleReady;
    const engine = (id, icon, title, note, badge) => `<button class="list-row engine" data-engine="${id}" aria-pressed="${state.speechEngine === id}">
        <span class="icon-tile lg">${ic(icon, 18)}</span>
        <span class="engine-copy">${title} <small>${badge}</small><span>${note}</span></span>
        ${state.speechEngine === id ? ic('checkCircle', 18) : ''}
        ${id === 'sensevoice' && !state.speechModelReady ? '<span class="voice-action">下载</span>' : ''}
      </button>`;
    return `<div class="inset-group"><div class="group-header">语音识别引擎</div><div class="group-list engine-list">
        ${engine('apple', 'cpu', '苹果系统语音', '系统原生神经引擎极速流式识别', '默认 · 神经引擎')}
        ${engine('sensevoice', 'waveform', '本地离线语音模型', '约 229 MB · 单独下载，支持中英日韩粤混说', state.speechModelReady ? '已就绪' : '未下载')}
      </div></div>
      <div class="inset-group"><div class="group-header">能力与配置</div><div class="group-list">
        ${picker('识别语言', 'speechLocale', ['中英混合自动识别', '简体中文', '繁体中文', '英语', '日语', '韩语'])}
        ${picker('默认输出风格倾向', 'outputScript', ['简体中文', '繁体中文'])}
        <div class="list-row plain-sep"><span class="engine-copy">运行状态<span>${ready ? '已就绪' : '需要准备或下载离线语音资源'}</span></span>
        ${ready ? ic('checkCircle', 18) : '<button class="voice-action" data-prepare>下载并准备</button>'}</div>
      </div></div>
      <div class="inset-group"><div class="group-header">采集</div><div class="group-list">${picker('采集方式', 'captureChoice', ['自动', '仅键盘', '仅画中画'])}</div></div>
      <div class="inset-group"><div class="group-header">后台保活</div><div class="group-list">
        <div class="list-row"><span class="engine-copy">画中画<span>设备不支持画中画</span></span></div>${toggle('pipAuto', '退后台自动保活')}
      </div></div>
      <div class="inset-group"><div class="group-header">声音</div><div class="group-list">${toggle('noiseReduction', '人声降噪')}</div></div>`;
  }
  function preview() {
    return renderRealQwertyKeyboard({ voicePos: state.kbVoicePos, heightPct: state.kbHeight });
  }
  function keyboard() {
    return `<div class="inset-group"><div class="group-header">键盘</div><div data-nav2-kb-preview-host>${preview()}</div></div>
      <div class="inset-group"><div class="group-header">键盘高度</div><div class="card flex-col">
        <div class="flex-between">高度比例<button class="link-btn" data-nav2-reset-kbh ${state.kbHeight === 100 ? 'hidden' : ''}>重置</button><span data-nav2-kbh-val>${state.kbHeight}%</span></div>
        <input type="range" aria-label="键盘高度" class="nav2-slider" min="90" max="120" step="10" value="${state.kbHeight}" data-nav2-range="kbHeight">
        <div class="flex-between tiny muted"><span>90%</span><span>100%</span><span>110%</span><span>120%</span></div>
      </div></div>
      <div class="inset-group"><div class="group-header">语音</div><div class="group-list">
        ${picker('语音按钮位置', 'kbVoicePos', ['顶部工具栏', '底部按键行', '仅长按空格'])}
        ${picker('空格键长按', 'kbSpace', ['按住录音', '移动光标'])}</div></div>${feedback()}
      <div class="inset-group"><div class="group-header">添加与切换键盘</div><div class="group-list">
        <button class="list-row" data-nav2-push="installation">添加 OpenLess 键盘${iosChevR()}</button>
        <button class="list-row" data-nav2-push="keyboardTrial">试用键盘${iosChevR()}</button></div></div>`;
  }
  function trial() {
    return `<textarea class="card trial-text" placeholder="试用键盘" aria-label="试用键盘"></textarea><div data-trial-keys>${preview()}</div>`;
  }
  function typing() {
    const toggles = { capitalization: '句首自动大写', punctuation: '智能标点', correction: '英文联想与自动纠错', fuzzy: '模糊拼音' };
    return `<div class="group-list">${picker('默认打字布局', 'typingLayout', ['中文全拼','英文键盘'])}</div>${feedback()}
      <div class="inset-group"><div class="group-header">智能输入</div><div class="group-list">
      ${Object.entries(toggles).map(([key, title]) => toggle(key, title)).join('')}
      </div></div>`;
  }
  return { titles, canSample, setSamples, emptyState, vocabulary, visibleWords, resetWordFilter, bindWords, wordMenu, bindWordMenu, styles, bindStyleSelection,
    settings, keyboard, trial, typing, voice, preview, leaveSelection };
})();

// Runs only in the adaptive artboard. Use the original phone's routes, SVGs,
// state and motion engine rather than keeping a second set of demo screens.
(() => {
  const mount = document.getElementById('view-blank');
  const body = document.body;
  const state = BLANK_STATE;
  const { primary, fabMenu } = DESIGN_SPEC.navV2;
  const tabs = primary.map(({ id, title }) => ({ id, title }));
  const actions = fabMenu.map(({ id, title }) => ({ id, title }));
  const settings = ['account', 'speechMethod', 'keyboardPrefs', 'typingPrefs', 'installation', 'keyboardTrial', 'audioEnhancement',
    'appearance', 'developer', 'help', 'releaseNotes', 'privacy', 'license'].map(id => ({
      id, title: nav2SubpageMeta(id).title.replace('OpenLess ', '')
    }));
  const layouts = ['cover', 'half', 'open', 'portrait', 'tablet', 'narrow', 'phone'];
  const scrollOffsets = new WeakMap();
  let previousRoute;
  let minimized = false;

  function sync() {
    const tab = tabs.find(item => item.id === state.tab);
    const route = state.subpage || state.tab;
    const firstPage = state.subStack[0] || state.subpage;
    const directory = state.tab === 'settings' && settings.some(item => item.id === firstPage);
    const styleDetail = state.tab === 'styles' && firstPage === 'styleDetail';
    const split = (directory || styleDetail) && ['open', 'half', 'tablet'].includes(body.dataset.layout);
    const visible = !state.contextBar && !state.historySelectMode && !state.stylesEditing &&
      (!state.subpage || body.classList.contains('duo') || split);
    if (previousRoute !== route || !visible) minimized = false;
    previousRoute = route;
    body.dataset.tab = state.tab;
    body.dataset.page = route;
    body.classList.toggle('split', split);
    body.classList.toggle('hide-dock', !visible);
    body.classList.toggle('minimized', minimized);
    const menu = mount.querySelector('.nav2-menu');
    if (menu) menu.inert = !state.menuOpen;
    const root = mount.querySelector('.nav2-root-body');
    root.inert = state.menuOpen || (Boolean(state.subpage) && !split);
    if (state.tab === 'styles') {
      for (const pill of root.querySelectorAll('[data-nav2-use-style]')) {
        const active = pill.dataset.nav2UseStyle === state.activeStyle;
        if (active && !pill.querySelector('svg')) pill.innerHTML = `当前风格${ic('checkCircle', 16)}`;
        if (!active && pill.textContent !== '使用') pill.textContent = '使用';
        pill.classList.toggle('selected', active);
      }
    }
    if (state.tab === 'vocab' && state.contextBar) {
      const done = root.querySelector('[data-nav2-exit-ctx]');
      if (done && done.textContent !== '完成') {
        done.className = 'link-btn';
        done.textContent = '完成';
      }
    }
    for (const link of root.querySelectorAll('[data-nav2-sub]')) {
      link.classList.toggle('current-setting', split && firstPage === link.dataset.nav2Sub);
    }
    for (const button of mount.querySelectorAll('[data-nav2-tab]')) {
      const current = button.dataset.nav2Tab === state.tab;
      button.setAttribute('aria-current', current ? 'page' : 'false');
      button.inert = minimized && !current;
      const label = button.querySelector('span').textContent;
      button.title = current && minimized ? '展开导航' : label;
      button.setAttribute('aria-label', current && minimized ? `展开导航，当前${label}` : label);
    }
    const title = state.subpage ? nav2SubpageMeta(route).title : tab.title;
    const position = body.classList.contains('vertical') ? '右侧竖排' : '底部横排';
    parent.postMessage({ type: 'page', route, title, tab: state.tab, position, minimized, visible,
      hasSamples: route === 'vocab' || route === 'history', canSample: iosPortrait.canSample(), samples: state.samples }, '*');
  }

  function minimize(value) {
    if (minimized === value || state.menuOpen || state.sheet || body.classList.contains('hide-dock')) return;
    minimized = value;
    sync();
  }

  // The reference phone nests these controls inside the outgoing root page.
  // Keep them in the shared stage so Duo can preserve them across pushes.
  mount.addEventListener('previewmount', () => {
    const stage = mount.querySelector('.nav2-stage');
    const controls = stage.querySelectorAll('.nav2-fab-backdrop, .lg-fab-field, .nav2-menu, .nav2-dock-pair');
    stage.append(...controls);
  });
  mount.addEventListener('previewchange', sync);
  mount.addEventListener('click', event => {
    const action = event.target.closest('[data-engine],[data-prepare]');
    if (!action) return;
    const scroller = action.closest('.nav2-scroll');
    const offset = scroller.scrollTop;
    const engine = action.dataset.engine;
    if (engine) state.speechEngine = engine;
    if (engine === 'sensevoice') state.speechModelReady = true;
    if (action.hasAttribute('data-prepare')) state.appleReady = true;
    updateInteractivePhone();
    mount.querySelector('.nav2-layer-sub .nav2-scroll').scrollTop = offset;
  });
  mount.addEventListener('click', event => {
    if (!event.target.closest('[data-nav2-reset-kbh]')) return;
    const summary = mount.querySelector('.nav2-root-body [data-nav2-sub=keyboardPrefs] .row-right span');
    if (summary) summary.textContent = `${state.kbHeight}%`;
  });
  mount.addEventListener('change', event => {
    const select = event.target.closest('[data-preference]');
    if (!select) return;
    state[select.dataset.preference] = select.value;
    if (select.dataset.preference === 'kbVoicePos') {
      const layer = select.closest('.nav2-layer-sub');
      const host = layer.querySelector('[data-nav2-kb-preview-host]');
      host.innerHTML = iosPortrait.preview();
      KubaiEngine.bindRoot(host);
      if (state.kbVoicePos === '仅长按空格') {
        state.kbSpace = '按住录音';
        layer.querySelector('[data-preference=kbSpace]').value = state.kbSpace;
      }
    }
    const summary = mount.querySelector('.nav2-root-body [data-nav2-sub=typingPrefs] .row-right span');
    if (summary) summary.textContent = state.typingLayout;
  });
  mount.addEventListener('input', event => {
    if (event.target.dataset.nav2Range !== 'kbHeight') return;
    const summary = mount.querySelector('.nav2-root-body [data-nav2-sub=keyboardPrefs] .row-right span');
    if (summary) summary.textContent = `${state.kbHeight}%`;
  });
  mount.addEventListener('click', event => {
    const key = event.target.closest('[data-trial-keys] .real-kb-key');
    if (!key) return;
    const field = mount.querySelector('.trial-text');
    const value = key.textContent.trim();
    if (key.classList.contains('space')) field.value += ' ';
    else if (key.classList.contains('ret')) field.value += '\n';
    else if (key.classList.contains('wide') && key.parentElement.lastElementChild === key) field.value = Array.from(field.value).slice(0,-1).join('');
    else if (value.length === 1) field.value += value;
  });
  mount.addEventListener('scroll', event => {
    const list = event.target;
    if (!list.matches('.nav2-scroll, .screen-body')) return;
    const y = Math.max(0, list.scrollTop);
    const delta = y - (scrollOffsets.get(list) || 0);
    if (y > 0 && Math.abs(delta) < 18) return;
    scrollOffsets.set(list, y);
    minimize(y > 44 && delta > 0);
  }, { capture: true, passive: true });

  mount.addEventListener('click', event => {
    const button = event.target.closest('[data-nav2-tab]');
    if (!button || button.dataset.nav2Tab !== state.tab) return;
    if (minimized || (!state.subpage && !state.menuOpen)) {
      event.stopPropagation();
      if (minimized) minimize(false);
      else mount.querySelector('.nav2-root-body .nav2-scroll')?.scrollTo({ top: 0, behavior: MotionV2.isReduced() ? 'instant' : 'smooth' });
    }
  }, true);

  // Scrub along the actual track, without treating a canceled gesture as a tap.
  mount.addEventListener('pointerdown', event => {
    const track = event.target.closest('.nav2-capsule');
    if (!track || minimized || !event.isPrimary || event.button !== 0) return;
    const buttons = [...track.querySelectorAll('[data-nav2-tab]')];
    const vertical = body.classList.contains('vertical');
    const axis = vertical ? 'clientY' : 'clientX';
    const bounds = track.getBoundingClientRect();
    const start = (vertical ? bounds.top : bounds.left) + 4;
    const length = (vertical ? bounds.height : bounds.width) - 8;
    const indicator = track.querySelector('.nav2-indicator');
    let target;
    function move(e) {
      if (e.pointerId !== event.pointerId) return;
      if (!target && Math.abs(e[axis] - event[axis]) < 6) return;
      track.setPointerCapture(e.pointerId);
      const progress = Math.min(buttons.length - 1, Math.max(0, (e[axis] - start) / length * buttons.length - .5));
      target = buttons[Math.round(progress)];
      track.classList.add('dragging');
      indicator.style.setProperty('--active-idx', progress);
    }
    function end(e) {
      if (e.pointerId !== event.pointerId) return;
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', end);
      window.removeEventListener('pointercancel', end);
      track.classList.remove('dragging');
      indicator.style.setProperty('--active-idx', buttons.findIndex(button => button.classList.contains('active')));
      if (target && e.type === 'pointerup' && target.dataset.nav2Tab !== state.tab) target.click();
    }
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', end);
    window.addEventListener('pointercancel', end);
  });

  window.addEventListener('keydown', event => {
    if (event.key !== 'Escape' || state.sheet || state.cornerMenu || state.liftedContext) return;
    if (state.menuOpen) window._nav2PhoneApi.setMenuOpenSmooth(false);
    else if (minimized) minimize(false);
    else if (state.subpage) {
      const buttons = mount.querySelectorAll('.nav2-layer-sub :is([data-nav2-back],[data-nav="back"])');
      buttons[buttons.length - 1]?.click();
    } else if (state.tab === 'settings' && state.settingsSearchOpen) mount.querySelector('[data-nav2-toggle-ssearch]')?.click();
  });

  window.addEventListener('message', event => {
    if (event.source !== parent || !event.data) return;
    const { command, value } = event.data;
    if (command === 'layout' && layouts.includes(value)) {
      if (state.menuOpen) window._nav2PhoneApi.setMenuOpenSmooth(false);
      body.dataset.layout = value;
      body.classList.toggle('vertical', ['cover', 'half', 'open'].includes(value));
      body.classList.toggle('duo', ['cover', 'half', 'open', 'portrait'].includes(value));
      sync();
    } else if (command === 'guides') {
      body.classList.toggle('guides', value === true);
    } else if (command === 'minimize') {
      minimize(value === true);
    } else if (command === 'samples') {
      iosPortrait.setSamples(value === true);
    } else if (command === 'route') {
      const api = window._nav2PhoneApi;
      if (tabs.some(item => item.id === value)) api.switchRootTabContinuous(value);
      else if (settings.some(item => item.id === value)) {
        if (state.tab !== 'settings') api.switchRootTabContinuous('settings');
        window._nav2PhoneApi.openSubpage(value, false);
      } else if (actions.some(item => item.id === value)) api.openSubpage(value, false);
    }
  });

  state.tab = 'vocab';
  mount.innerHTML = '<div id="blank-interactive-phone"></div>';
  updateInteractivePhone();
  parent.postMessage({ type: 'routes', tabs, actions, settings }, '*');
})();
