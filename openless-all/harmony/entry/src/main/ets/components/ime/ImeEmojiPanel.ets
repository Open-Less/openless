import { inputSession as session, imeStorage } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { BOTTOM_SAFE_INSET_VP } from '../../inputmethod/PanelLayout'

// Category paths are authored in vp; Path.commands expects px.
function scaleEmojiPathCommands(commands: string, scale: number): string {
  const tokens = commands.match(/[A-Za-z]|-?\d*\.?\d+/g)
  if (!tokens) return commands
  const out: string[] = []
  for (const token of tokens) {
    if (/^[A-Za-z]$/.test(token)) out.push(token)
    else {
      const rounded: number = Math.round(Number(token) * scale * 100) / 100
      out.push(String(rounded === 0 ? 0 : rounded))
    }
  }
  return out.join(' ')
}

/**
 * Emoji / kaomoji panel.
 *
 * The host paints the reserved bottom band separately. The panel and
 * its tab hit targets stay within the keyboard body.
 *
 * Bottom bar (HM-Q7 redo): a fixed left "return" cell, a horizontally
 * scrolling category strip in the middle (layoutWeight 1), and a fixed
 * right backspace key that never scrolls away. The whole bar uses the
 * keyboard background colour, so there is no contrasting strip.
 *
 * Each mode filters the shared recent history before adding its own defaults.
 */

const RECENT_DEFAULT: string[] = [
    "😀", "😂", "🤣", "😍", "🥰", "😊",
    "😘", "😉", "😎", "🙏", "👍", "❤️",
    "🔥", "🎉", "👏", "🙌", "🌹", "☀️",
    "⭐", "🍰", "☕", "💯", "✅", "💡",
    "👀", "😭", "😅", "🥹", "🤓", "🫶",
    "🐶", "🐱",
]

// HM-EMOJI (task-54): extra emoji rounds appended to the base groups so
// every emoji category fills more than a screen of pages.
const EMOJI_EXTRA: Record<string, string[]> = {
  '常用': [
    "🤝", "💪", "🧠", "🫡", "🤌", "✨", "🌙", "⛅", "🌈", "💧",
    "🍎", "🍜", "🧋", "🎂", "🎄", "🎆", "🎮", "🎧", "📚", "🚀",
    "🏆", "🥇", "💎", "🔔", "📌", "🔗", "🧧", "🀄", "🀙", "🀓",
  ],
  '笑脸': [
    "🥲", "🥳", "🤠", "🥸", "🤯", "🤥", "😬", "🫠", "🫤", "🫢",
    "😧", "😨", "😰", "😥", "😢", "😭", "😱", "😖", "😞", "😟",
    "😤", "😡", "😠", "🤬", "😈", "👿", "💀", "💩", "🤡", "👻",
    "👽", "🤖", "😺", "😸", "😹", "😻", "😼", "😽", "🙀", "😿",
  ],
  '人物手势': [
    "✍️", "🦶", "🦵", "🦷", "🦴", "🗣️", "👤", "👥", "🧑", "👨",
    "👩", "🧓", "👴", "👵", "🙍", "🙎", "🙅", "🙆", "💁", "🙋",
    "🙇", "🤦", "🤷", "🕵️", "💃", "🕺", "👯", "🧘", "🏃", "🚶",
    "🧎", "🦸", "🦹", "🧙", "🧚", "🧛", "🧜", "🧝", "🧞", "🧟",
  ],
  '动物自然': [
    "🐴", "🐑", "🐐", "🐫", "🦒", "🐘", "🦏", "🦛", "🐁", "🐀",
    "🐿️", "🦔", "🐇", "🦇", "🐻‍❄️", "🐾", "🦃", "🐓", "🐣", "🦜",
    "🦚", "🕊️", "🦢", "🦩", "🐊", "🐍", "🦎", "🦖", "🌲", "🌳",
    "🌴", "🌱", "🌿", "☘️", "🍀", "🍁", "🍂", "🌾", "🌺", "🌼",
    "🌷", "🪷", "🌊", "🌋", "🗻", "🏜️", "🏝️", "🌅", "🌄", "🌠",
  ],
  '美食饮品': [
    "🥬", "🥦", "🫑", "🥒", "🌶️", "🧄", "🧅", "🍄", "🥜", "🌰",
    "🫘", "🍙", "🍚", "🍛", "🍜", "🍝", "🍠", "🍢", "🍣", "🍤",
    "🍥", "🥮", "🍡", "🥟", "🥠", "🥡", "🍦", "🧁", "🥧", "🍫",
    "🍬", "🍭", "🍮", "🍯", "🍼", "🥛", "🧉", "🧊", "🥤", "🧃",
  ],
  '活动旅行': [
    "🏐", "🏈", "🏉", "🥏", "🎳", "🏑", "🏒", "🥍", "🏏", "🥊",
    "🥋", "🤿", "🎽", "🛹", "🛼", "🛷", "⛸️", "🥌", "🎯", "🪁",
    "🎱", "🪀", "🪃", "🪩", "🎰", "🧩", "🚙", "🛻", "🚚", "🚛",
    "🛵", "🚤", "🛳️", "⛴️", "🗺️", "🧭", "🏕️", "🎑", "🏔️", "🗼",
  ],
  '物品符号': [
    "🖱️", "🕹️", "💾", "💿", "📀", "📼", "📹", "📡", "🔎", "🔬",
    "🔭", "🧪", "🧬", "💊", "🩹", "🧸", "🪆", "🪑", "🛏️", "🚪",
    "🪟", "🪞", "🧴", "🧹", "🧺", "🧻", "🧼", "♠️", "♥️", "♦️",
    "♣️", "🃏", "🔇", "🔊", "🎵", "🎶", "🪄", "🪅", "🎖️", "🎗️",
  ],
}

// HM-EMOJI (task-54): additional kaomoji rounds extending the kaomoji class.
const KAOMOJI_EXTRA: string[] = [
    "(^-^*)", "（＾ｖ＾）", "ヾ(≧▽≦*)o", "ヾ(´︶`♡)ﾉ", "（*゜－＾*）", "(≧ω≦)/",
    "ヽ(°〇°)ﾉ", "ヾ(•ω•`)o", "(◍•ᴗ•◍)", "(❁´◡`❁)", "( ˘ ³˘)♥", "( ˊᵕˋ )",
    "( ˙ ꒳ ˙ )", "( ˃̵ᴗ˂̵ )", "( ´ ▽ ` )", "( ˶ˆᗜˆ˵ )", "(˶˃ ᵕ ˂˶)", "( ˶'ᵕ'˶)",
    "(ᗒᗣᗕ)՞", "(ᗒᗩᗕ)", "( •̀ ω •́ )✧", "(๑ᵕ⌓ᵕ̤)", "(๑˃̵ᴗ˂̵)✧", "(๑ᵔ⤙ᵔ๑)",
    "(*≧∀≦*)", "(*°▽°*)", "(*๓´╰╯`๓)♡", "(っ˘ω˘ς)", "( ᴗ̀ ᴗ )́", "( ˘ω˘ )",
    "٩(ˊᗜˋ*)و", "ヾ(≧∇≦*)ゝ", "(◍´ಲ`◍)", "(oﾟ▽ﾟ)o", "(☆ω☆)☆", "(☆▽☆)☆",
    "(๑¯◡¯๑)", "(˶ᵔ ᵕ ᵔ˶)", "(:˒[￣])", "(˘･_･˘)", "( ˘•ω•˘ )", "( ˘▽˘)っ♨",
    "(_ _|||)", "(⊙_⊙;)", "(⌐■_■)", "(¬‿¬)ﾉ", "(￢_￢;)", "(¦3ꇤ[▓▓]",
    "(　´∀｀)", "(・∀・)ｲｲ!!", "(σ･ω･)σ", "(σﾟｰﾟ)σ", "٩( 'ω' )و", "((o(´∀｀)o))",
    "((´д｀))", "Σ(￣□￣;)", "Σ(Ｔ0Ｔ)", "Σ(ﾟ∀ﾟ;)", "ΣΣ(ﾟДﾟ;)", "(・(ェ)・)",
    "ヽ(´ー｀)ノ", "ヽ(´ω`ﾉ)", "ヽ(ﾟ∀ﾟ)ﾉ", "ヽ(✿ﾟ▽ﾟ)ノ", "(=ﾟωﾟ)ﾉ", "(¬_¬ )",
    "( ͡° ͜ʖ ͡°)", "( ͡ᵔ ͜ʖ ͡ᵔ )", "ᕙ(⇀‸↼‶)ᕗ", "ᕦᕤ", "(ᵔᴥᵔ)", "( ͡°╭͜ʖ╮͡° )",
    "(¬､¬)", "(◉‿◉)", "(◔◡◔)", "(◕‿-)✎",
]

const GROUPS: [string, string[]][] = [
  ['常用', [
    "😀", "😊", "😂", "🤣", "😍", "🥰",
    "😘", "😉", "😎", "🤓", "🥹", "😭",
    "😅", "🙏", "👍", "❤️", "🔥", "🎉",
    "🌹", "☀️", "🌙", "⭐", "🍰", "☕",
    "🍺", "⚽", "🚗", "✈️", "🎁", "💯",
    "✅", "❌", "💡", "👀", "👏", "🙌",
    "🫶", "❤️‍🔥", "😴", "🤍", "🐶", "🐱",
    "🌸", "🎈", "🧧", "💖",
  ]],
  ['笑脸', [
    "😀", "😃", "😄", "😁", "😆", "😅",
    "🤣", "😂", "🙂", "🙃", "😉", "😊",
    "😇", "🥰", "😍", "🤩", "😘", "😗",
    "😋", "😛", "😜", "🤪", "😝", "🤑",
    "🤗", "🤭", "🤔", "🤨", "😐", "😑",
    "😶", "😏", "😒", "🙄", "😬", "😌",
    "😔", "😪", "😴", "😷",
  ]],
  ['人物手势', [
    "👋", "🤚", "✋", "🖖", "👌", "🤌",
    "🤏", "✌️", "🤞", "🫰", "🤟", "🤘",
    "🤙", "👈", "👉", "👆", "👇", "☝️",
    "👍", "👎", "✊", "👊", "👏", "🙌",
    "🫶", "👐", "🤲", "🤝", "🙏", "💪",
    "🤳", "💅", "👀", "👂", "👃", "👄",
    "👅",
  ]],
  ['动物自然', [
    "🐶", "🐱", "🐭", "🐹", "🐰", "🦊",
    "🐻", "🐼", "🐨", "🐯", "🦁", "🐮",
    "🐷", "🐸", "🐵", "🐔", "🐧", "🐦",
    "🦆", "🦉", "🦄", "🐝", "🦋", "🐢",
    "🐙", "🦀", "🐠", "🐬", "🐳", "🦈",
    "🌸", "🌻", "🌹", "🌍", "🔥", "💧",
    "⭐", "🌈", "☀️", "❄️",
  ]],
  ['美食饮品', [
    "🍎", "🍐", "🍊", "🍋", "🍌", "🍉",
    "🍇", "🍓", "🍒", "🍑", "🥭", "🍍",
    "🥥", "🍅", "🍆", "🥑", "🌽", "🥕",
    "🍞", "🧀", "🍳", "🥓", "🍔", "🍟",
    "🍕", "🌭", "🍰", "🎂", "🍩", "🍪",
    "☕", "🍵", "🧋", "🍺", "🍷", "🥂",
    "🍾",
  ]],
  ['活动旅行', [
    "⚽", "🏀", "🎾", "🏓", "⛳", "🎣",
    "🚗", "🚕", "🚌", "🚆", "🚇", "✈️",
    "🚁", "⛵", "🏍️", "🚲", "🚀", "🛸",
    "🎡", "🎢", "🎠", "🏖️", "🏔️", "🏊",
    "🚴", "🏃", "🎸", "🎺", "🥁", "🎨",
    "🎭", "🎬", "🎤", "🎧", "🎮", "🎲",
    "🏆", "🥇",
  ]],
  ['物品符号', [
    "⌚", "📱", "💻", "⌨️", "🖨️", "📷",
    "🎥", "📺", "⏰", "🔋", "💡", "🔦",
    "💰", "💳", "💎", "🔧", "🔨", "⚙️",
    "✂️", "📌", "📎", "📏", "🖊️", "✏️",
    "📝", "📚", "🔍", "🔒", "🔑", "🔔",
    "💬", "❤️", "💔", "💯", "✅", "❌",
    "♻️", "🎁", "🎈", "🎉", "⚡", "☁️",
  ]],
  ['颜文字', [
    "(＾▽＾)", "(*^▽^*)", "(≧▽≦)", "ヽ(・∀・)ﾉ", "(⌒‿⌒)", "(✧∀✧)",
    "(*≧ω≦*)", "(o´▽`o)", "(｡･ω･｡)", "(=^･ω･^=)", "(๑•̀ㅂ•́)و✧", "(づ｡◕‿‿◕｡)づ",
    "(⁄ ⁄•⁄ω⁄•⁄ ⁄)", "(・ω<)", "(◕‿◕)", "ʕ•ᴥ•ʔ", "╮(￣▽￣)╭", "(￣ω￣;)",
    "(¬_¬)", "Σ(°ロ°)", "(⊙_⊙)", "(O_O;)", "ヽ(*・ω・)ﾉ", "＼(＾▽＾)／",
    "(≧∇≦)", "(¬‿¬)", "(●_●)", "(☆ω☆)", "(★ω★)", "(ﾉ≧∇≦)ﾉ",
    "ヽ(´▽`)/", "ヽ(*´∀`)ﾉ", "(´∀｀)σ", "(づ￣▽￣)づ", "(つ･ω･)つ", "(つ≧▽≦)つ",
    "(♡ω♡)", "(♥‿♥)", "(´꒳`)♡", "(*´ω｀*)", "(o´∀`o)", "(o^▽^o)",
    "(o˘▽˘o)", "(｡♥‿♥｡)", "(´｡• ω •｡`)", "(•̀ᴗ•́)و", "(ง •̀_•́)ง", "(ง'̀-'́)ง",
    "(￣へ￣)", "(￣^￣)", "(￣ε￣)", "(╯‵□′)╯︵┻━┻", "┻━┻＝(￣_￣)ノ", "(╯°□°）╯",
    "(*ﾟ▽ﾟ*)", "(•ω•)", "(•ㅅ•)", "(・∀・)", "(ω)", "qwq",
    "QwQ", "T_T", "_(:з」∠)_", "(´Д`)", "(´・ω・`)", "(；一_一)",
    "(◔_◔)", "(◕_◕)", "(O_O)", "(⊙﹏⊙)", "Σ(ﾟдﾟ;)", "(ﾟДﾟ)",
    "(ΦωΦ)", "(☆▽☆)", "(๑˃ᴗ˂)ﻭ", "(๑¯∀¯๑)", "(•̀∀•́)", "(▰˘◡˘▰)",
    "(ᵔᵕᵔ)", "(¬▽¬)", "(¬ω¬)", "(ﾉω<)", "(oωo)", "(´･ω･`)",
    "(；´∀｀)", "ヽ(●´∀`)ﾉ♪", "(つ´ω`)つ", "(╯╰╯)", "(๑•̀ㅁ•́๑)", "(๑•̀૩•́๑)",
    "٩(๑•̀ω•́๑)۶", "(๑˃̶͈̀◡˂̶͈́๑)", "(˃̵ᴗ˂̵)", "(ง°̀_°́)ง", "(ノ｀Д´)ノ", "(ﾉಥωಥ)ﾉ",
    "(ಥ﹏ಥ)", "(╥﹏╥)", "(╯﹏╰||)", "(╮(╯▽╰)╭)", "(´･ᴗ･`)", "(´｡• ᵕ •｡`)",
    "♪(•ω•)∫", "(っ•̀ᴗ•́)っ", "(⌒▽⌒)", "(⌒ω⌒)", "(✿◠‿◠)", "(✿◕‿◕)",
    "(●´ω｀●)", "(●´▽｀●)", "(´ω`)", "(´∇`)", "(´-ω-`)", "(*˘︶˘*)",
    "(*˘▽˘*)", "(◕ω◕)", "(◕ᴥ◕)", "(•ᴥ•)", "(´▽‘)", "(⁄ ⁄ ω ⁄ ⁄)",
    "(⁄ ⁄>ω<⁄ ⁄)", "(//ω//)", "(///▽///)", "(；^^)＼", "(((((；ﾟДﾟ))))", "(´；ω；`)",
    "(´；д；`)", "(；ω；)", "(T⌓T)", "(╯﹏╰)", "(；◇；)", "(°◇° )",
    "(⊙_⊙ )", "(๑ō౪ō๑)", "(๑˃̵ᴗ˂̵)و", "(๑'ω')ﾉﾞ", "(๑•̀ω•́๑)", "(๑•̀ㅁ•́๑)و✧",
    "(๑•̀⌄•́๑)۶", "(๑•̀ㅂ•́)ﻭ✧", "(ᵕ≔ᵕ)و", "(ᵕ≔ᵕ)", "(ᵒ̤̑◡ᵒ̤̑)", "(ᵔᵕᵔ)♡",
    "(ू•ᴗ•ू)ω", "(ू•ω•ू)ω", "(ू•.•ू)ω", "ʕ•̫͡•ʕ", "(•̫͡•ʕ)♡", "(ृ०˳०)ृ",
    "Σ(°ロ°)！", "(；ﾟДﾟ)", "(°Д° )", "(ﾟﾛﾟ)", "(ﾟωﾟ)！", "(ΦωΦ)フフ",
    "(ΦεΦ)", "(´ε`)", "(´〜`)", "(´ー`)", "(´＿`)", "(´A`)",
    "(´з`)", "(´▽`ʃ)", "(・ε・)", "(・ω・)ノ", "(๑•̀ω•́ฅ)", "(=^･ω･^=)ฅ",
    "(ฅ•ω•ฅ)", "(ฅ^•ﻌ•^ฅ)", "(ฅ՞•ﻌ•՞ฅ)", "(๑˃̶͈◡˂̶͈๑)",
  ]],
  ['爱心情感', [
    "❤️", "🧡", "💛", "💚", "🩵", "💙", "💜", "🩷",
    "🤎", "🖤", "🩶", "🤍", "💔", "❤️‍🔥", "❤️‍🩹", "❣️",
    "💕", "💞", "💓", "💗", "💖", "💘", "💝", "💟",
    "💌", "💋", "🫶", "💐", "🌹", "🥀", "🫂", "🫰",
    "💢", "💥", "💫", "💦", "💨", "🕳️", "💬", "🗨️",
    "🗯️", "💭", "💤", "💯",
  ]],
  ['天气星空', [
    "☀️", "🌤️", "⛅", "🌥️", "☁️", "🌦️", "🌧️", "⛈️",
    "🌩️", "🌨️", "❄️", "☃️", "⛄", "🌬️", "💨", "🌪️",
    "🌫️", "🌈", "☔", "☂️", "🌂", "⚡", "🔥", "💧",
    "🌊", "🫧", "🌡️", "🌀", "🌅", "🌄", "🌇", "🌆",
    "🌃", "🌌", "🌠", "☄️", "🪐", "🌍", "🌎", "🌏",
    "🌐", "🌑", "🌒", "🌓", "🌔", "🌕", "🌖", "🌗",
    "🌘", "🌙", "🌚", "🌛", "🌜", "🌝", "🌞", "⭐",
    "🌟", "✨",
  ]],
  ['标记符号', [
    "✅", "☑️", "✔️", "❌", "❎", "⭕", "🚫", "⛔",
    "⚠️", "❗", "❕", "❓", "❔", "⁉️", "‼️", "ℹ️",
    "🔰", "♻️", "➕", "➖", "➗", "✖️", "🟰", "♾️",
    "🔴", "🟠", "🟡", "🟢", "🔵", "🟣", "🟤", "⚫",
    "⚪", "🟥", "🟧", "🟨", "🟩", "🟦", "🟪", "🟫",
    "⬛", "⬜", "🔶", "🔷", "🔸", "🔹", "🔺", "🔻",
    "⬆️", "↗️", "➡️", "↘️", "⬇️", "↙️", "⬅️", "↖️",
    "↕️", "↔️", "↩️", "↪️", "🔄", "🔃", "🔙", "🔚",
    "🔛", "🔜", "🔝", "#️⃣", "*️⃣", "0️⃣", "1️⃣", "2️⃣",
    "3️⃣", "4️⃣", "5️⃣", "6️⃣", "7️⃣", "8️⃣", "9️⃣", "🔟",
  ]],
]

// HM-EMOJI (task-54): merge the extension rounds into the base groups, deduping
// (first occurrence wins, original order kept) so the extras are a pure additive
// expansion of the same categories.
for (const entry of GROUPS) {
  const extra = EMOJI_EXTRA[entry[0]] ?? []
  const seen: Set<string> = new Set<string>(entry[1])
  for (const value of extra) {
    if (!seen.has(value)) {
      seen.add(value)
      entry[1].push(value)
    }
  }
}
// 手工分类也注册到全部与最近使用的索引。
const FACE_COLLECTIONS: [string, string[]][] = [
  ['问候', ['ヾ(＾∇＾)', '(*・ω・)ﾉ', '(*ﾟｰﾟ)ゞ', 'ヾ(＠⌒ー⌒＠)ノ', '(｡･∀･)ﾉﾞ', '(￣▽￣)ノ', 'ヾ(＾-＾)ノ', '( ´ ▽ ` )ﾉ', 'ヾ(・ω・*)', '(*´∀`)ﾉ']],
  ['生气', ['(╬ಠ益ಠ)', '(＃｀皿´)', '(눈益눈)', 'ヽ(｀⌒´)ﾉ', '(╬￣皿￣)', '٩(๑`^´๑)۶', '(ꐦ°᷄д°᷅)', '(＃￣ω￣)', '(ノ｀Д´)ノ', '(╯°□°)╯︵ ┻━┻']],
  ['害羞', ['(*ﾉωﾉ)', '(〃ω〃)', '(⁄ ⁄•⁄ω⁄•⁄ ⁄)', '(*/▽＼*)', '(〃▽〃)', '(//ω//)', '(⁄ ⁄>⁄ ▽ ⁄<⁄ ⁄)', '(*μ_μ)', '(*/ω＼*)', '(〃∀〃)ゞ']],
  ['无奈', ['┐(￣ヘ￣)┌', '┐(´ー｀)┌', '╮(╯▽╰)╭', '(￣▽￣;)ゞ', '(；一_一)', '┐(‘～`;)┌', '(눈_눈)', '╮(￣ω￣;)╭', '(－‸ლ)', '(￣ω￣;)']],
  ['困倦', ['(－ω－) zzZ', '(￣o￣) zZ', '(∪｡∪)｡｡｡zzz', '(_ _).｡o○', '(ρω－)o', '(´～`) zZ', '(＿ ＿*) Z z z', '(－_－) zzZ', '(ᴗ˳ᴗ)💤', '( ˘ω˘ )ｽﾔｧ']],
  ['猫咪', ['ฅ(＾・ω・＾ฅ)', '(=^･ω･^=)', '(=｀ω´=)', '(=ＴェＴ=)', '(=ↀωↀ=)', 'ฅ(•ㅅ•❀)ฅ', '(=^-ω-^=)', '(=￣ω￣=)', '(^・ω・^ )', 'ฅ(≚ᄌ≚)ฅ']],
  ['抱抱', ['(づ｡◕‿‿◕｡)づ', '(っ´▽｀)っ', '⊂(・﹏・⊂)', '⊂(￣▽￣)⊃', '(つ≧▽≦)つ', '(っ˘̩╭╮˘̩)っ', '⊂(´• ω •`⊂)', '(づ￣ ³￣)づ', '(っ´ω`)ﾉ', '(つ •́ω•̀)つ']],
  ['庆祝', ['(*ﾟ▽ﾟ)ﾉ★+☆', 'ヽ(ﾟ▽ﾟ*)乂(*ﾟ▽ﾟ)ﾉ', '☆彡(ﾉ^ ^)ﾉ', '♪ヽ(´▽｀)/', '(*￣∇￣)ノ☆', '(*≧∀≦)ﾉﾞ★', '♪┏(・o･)┛♪', '✧٩(ˊωˋ*)و✧', 'ヽ(*⌒∇⌒*)ﾉ', '♪(┌・。・)┌']],
]
for (const collection of FACE_COLLECTIONS) KAOMOJI_EXTRA.push(...collection[1])
for (const value of KAOMOJI_EXTRA) {
  const entry = GROUPS.find((e: [string, string[]]) => e[0] === '颜文字')
  if (entry && !entry[1].includes(value)) entry[1].push(value)
}
function categoryValues(name: string): Set<string> {
  for (const entry of GROUPS) {
    if (entry[0] === name) return new Set<string>(entry[1])
  }
  return new Set<string>()
}
const KAOMOJI_VALUES: Set<string> = categoryValues('颜文字')
const EMOJI_TABS: string[] = GROUPS.map((entry: [string, string[]]) => entry[0]).filter((name: string) => name !== '颜文字')
const KNOWN: Set<string> = (() => {
  const all: string[] = []
  for (const entry of GROUPS) all.push(...entry[1])
  return new Set<string>(all)
})()
// 基于本地字符特征建索引；全部页保留每一条原始颜文字。
const FACE_TABS: string[] = ['开心', '难过', '惊讶', '喜欢', '加油']
const FACE_MARKS: string[] = ['(^.^)', '(ToT)', '(°o°)', '(♡ω♡)', '(ง•̀_•́)ง',
  '(^ω^)ﾉ', '(ಠ益ಠ)', '(//ω//)', '(¬_¬)/', '(-.-)z', '=^ω^=', '(つωつ)', '♪(^o^)', '(…)']
const FACE_GROUPS: string[][] = [
  Array.from(KAOMOJI_VALUES).filter((v: string) => /[▽∇∀‿◡ᵕ⌒]/.test(v)),
  Array.from(KAOMOJI_VALUES).filter((v: string) => /[ಥ╥﹏；T]|qwq/i.test(v)),
  Array.from(KAOMOJI_VALUES).filter((v: string) => /[Σ⊙°ﾟロД]/.test(v)),
  Array.from(KAOMOJI_VALUES).filter((v: string) => /[♡♥づつ]/.test(v)),
  Array.from(KAOMOJI_VALUES).filter((v: string) => /[งو۶ﻭ]/.test(v)),
]
for (const collection of FACE_COLLECTIONS) {
  FACE_TABS.push(collection[0])
  FACE_GROUPS.push(collection[1])
}
FACE_TABS.push('全部')
FACE_GROUPS.push(Array.from(KAOMOJI_VALUES))
const TAB_PATHS: Record<string, string> = {
  '常用': 'M11 2 L14 8 L21 9 L16 14 L17 21 L11 18 L5 21 L6 14 L1 9 L8 8 Z',
  '笑脸': 'M11 2 C23 2 23 20 11 20 C-1 20 -1 2 11 2 Z M8 8 L8 9 M14 8 L14 9 M7 13 Q11 18 15 13',
  '人物手势': 'M4 19 L4 12 Q4 8 8 8 L14 8 Q18 8 18 12 L18 19 Z M11 2 C16 2 16 8 11 8 C6 8 6 2 11 2 Z',
  '动物自然': 'M3 12 L3 3 L8 6 Q11 5 14 6 L19 3 L19 12 C19 22 3 22 3 12 Z M7 11 L7 12 M15 11 L15 12 M10 14 L11 15 L12 14',
  '美食饮品': 'M11 7 C0 1 2 22 11 19 C20 22 22 1 11 7 L10 3 M12 5 Q13 2 16 2',
  '活动旅行': 'M2 17 L2 11 L5 5 L17 5 L20 11 L20 17 Z M2 11 L20 11 M6 14 L7 14 M15 14 L16 14 M5 17 L5 19 M17 17 L17 19',
  '物品符号': 'M8 16 C8 13 4 13 4 9 C4 0 18 0 18 9 C18 13 14 13 14 16 Z M9 19 L13 19',
  '爱心情感': 'M11 19 C-8 7 7 -1 11 7 C15 -1 30 7 11 19 Z',
  '天气星空': 'M11 6 C18 6 18 16 11 16 C4 16 4 6 11 6 Z M11 1 L11 3 M11 19 L11 21 M1 11 L3 11 M19 11 L21 11 M4 4 L5 5 M17 17 L18 18 M4 18 L5 17 M17 5 L18 4',
  '标记符号': 'M3 3 L19 3 L19 19 L3 19 Z M6 11 L10 15 L16 8',
}
const RECENT_MAX: number = 48
// HM-EMOJI (task-54): hard cap for the emoji surface. The host hands the
// panel the keyboard body; a user-cranked keyboard size setting must
// not stretch the emoji page into an oversized surface, so the root column
// clamps itself (the grid inside then simply scrolls).
const EMOJI_PANEL_MAX_HEIGHT: number = 520

@Component
export struct EmojiTab {
  @Prop label: string = ''
  @Prop glyph: string = ''
  @Prop selected: boolean = false
  @Prop back: boolean = false
  onTap: () => void = () => {
  }

  build() {
    Stack() {
      if (this.back) {
        Text('返回').fontSize(18).fontColor(ImeTheme.label)
      } else if (this.label === '最近') {
        Circle().width(19).height(19).fill(Color.Transparent).strokeWidth(1.4)
          .stroke(this.selected ? ImeTheme.label : ImeTheme.secondary)
        Polyline().width(19).height(19).points([[9.5, 4], [9.5, 9.5], [14, 14]])
          .fill(Color.Transparent).strokeWidth(1.4).strokeLineJoin(LineJoinStyle.Round)
          .stroke(this.selected ? ImeTheme.label : ImeTheme.secondary)
      } else if (this.glyph.length === 0) {
        Path().width(22).height(22).commands(scaleEmojiPathCommands(TAB_PATHS[this.label], this.getUIContext().vp2px(1)))
          .fill(Color.Transparent).strokeWidth(1.6).strokeLineJoin(LineJoinStyle.Round)
          .stroke(this.selected ? ImeTheme.label : ImeTheme.secondary)
      } else {
        Text(this.glyph).width(50).maxLines(1).minFontSize('10vp').maxFontSize('14vp')
          .fontColor(this.selected ? ImeTheme.label : ImeTheme.secondary).textAlign(TextAlign.Center)
      }
    }
    .width(this.back ? 62 : (this.glyph.length > 0 ? 52 : 44))
    .height(44)
    .backgroundColor(this.back ? ImeTheme.functionKey :
      (this.selected ? ImeTheme.functionKey : Color.Transparent))
    .borderRadius(7)
    .accessibilityText(this.label)
    .onClick(() => this.onTap())
  }
}

@Component
export struct ImeEmojiPanel {
  @LocalStorageProp('imeReducedMotion') reducedMotion: boolean = false
  @Link panel: string
  @Prop outerLeft: number = 5
  @Prop outerRight: number = 5
  @LocalStorageProp('kaomojiRecent') recent: string[] = []
  private canEditNow(): boolean {
    return imeStorage.get<boolean>('connected') === true && !imeStorage.get<boolean>('actorBlocked') &&
      !imeStorage.get<boolean>('pendingCommit') && !imeStorage.get<boolean>('commitNeedsConfirmation') &&
      !imeStorage.get<boolean>('writeInFlight') && !imeStorage.get<boolean>('voiceHolding') &&
      imeStorage.get<string>('voicePhase') === 'idle' && (imeStorage.get<boolean>('actorActive') === true ||
      imeStorage.get<boolean>('chinese') === false || imeStorage.get<boolean>('rimeReady') === true)
  }

  private editEmoji(value?: string): void {
    if (!this.canEditNow()) return
    if (value === undefined) session.backspace()
    else if (value) session.insertKaomoji(value)
  }
  @LocalStorageProp('chinese') chinese: boolean = true
  @LocalStorageProp('keyboardBottomSafeInset') safeInset: number = BOTTOM_SAFE_INSET_VP
  @State category: string = '常用'
  @State private faceIndex: number = 0
  // HM-EMOJI (task-54): bumping this per switch re-keys the grid so the
  // transition animation below replays on every tab change, not just mount.
  @State pageEnter: number = 0
  private scroller: Scroller = new Scroller()
  private tabScroller: Scroller = new Scroller()

  private isKaomojiCategory(): boolean {
    return this.category === '颜文字'
  }

  private heading(): string {
    if (this.isKaomojiCategory()) return this.faceIndex < 0 ? '最近' : FACE_TABS[this.faceIndex]
    if (this.category === '常用' || this.category === '最近') return this.category
    return this.chinese ? `表情 · ${this.category}` : `Emoji · ${this.category}`
  }

  private recentItems(): string[] {
    const out: string[] = []
    const seen: Set<string> = new Set<string>()
    const faces = this.isKaomojiCategory()
    for (const value of this.recent) {
      if (!seen.has(value) && KNOWN.has(value) && KAOMOJI_VALUES.has(value) === faces) {
        seen.add(value)
        out.push(value)
      }
    }
    for (const value of (faces ? FACE_GROUPS[0] : RECENT_DEFAULT)) {
      if (!seen.has(value)) {
        seen.add(value)
        out.push(value)
      }
    }
    return out.slice(0, RECENT_MAX)
  }

  private items(): string[] {
    if (this.isKaomojiCategory()) return this.faceIndex < 0 ? this.recentItems() : FACE_GROUPS[this.faceIndex]
    if (this.category === '最近') return this.recentItems()
    for (const entry of GROUPS) {
      if (entry[0] === this.category) return entry[1]
    }
    return GROUPS[0][1]
  }

  @State private gridWidth: number = 0
  private columns(): number {
    if (this.category === '颜文字') {
      return this.gridWidth > 0 ? Math.max(1, Math.min(8, Math.floor((this.gridWidth - 28) / 72))) : 3
    }
    if (this.gridWidth <= 0) return 8
    const maxCols = Math.max(8, Math.min(18, Math.floor((this.gridWidth - 30) / 56)))
    return Math.max(1, Math.min(maxCols, Math.floor((this.gridWidth - 30) / 38)))
  }

  private glyphSizeFor(): number {
    return this.isKaomojiCategory() ? 14 : 28
  }

  private gridKey(): string {
    // Includes the category so ArkUI rebuilds the ForEach children when
    // switching tabs even where two groups share a glyph at index 0, and
    // pageEnter so the switch transition replays on every tab change.
    return `${this.category}|${this.faceIndex}|${this.pageEnter}`
  }

  private showFace(index: number): void {
    this.tabScroller.scrollToIndex(index + 1, false, ScrollAlign.CENTER)
    if (this.faceIndex === index) return
    this.faceIndex = index
    this.pageEnter++
    this.scroller.scrollTo({ xOffset: 0, yOffset: 0 })
  }

  private switchMode(faces: boolean): void {
    this.faceIndex = 0
    this.tabScroller.scrollTo({ xOffset: 0, yOffset: 0 })
    this.selectCategory(faces ? '颜文字' : EMOJI_TABS[0])
  }

  private show(category: string, tabIndex: number): void {
    this.tabScroller.scrollToIndex(tabIndex, false, ScrollAlign.CENTER)
    if (category !== this.category) this.selectCategory(category)
  }

  private selectCategory(category: string): void {
    this.category = category
    this.pageEnter++
    this.scroller.scrollTo({ xOffset: 0, yOffset: 0 })
  }

  build() {
    Column() {
      Row({ space: 4 }) {
        Text(this.heading()).fontSize(13).fontColor(ImeTheme.secondary).layoutWeight(1).maxLines(1)
        Row() {
          ForEach(['Emoji', '颜文字'], (name: string, index: number) => {
            Text(name).fontSize('12vp').height(28).layoutWeight(1).textAlign(TextAlign.Center).borderRadius(14)
              .minFontSize('9vp').maxFontSize('12vp').maxLines(1)
              .fontColor(ImeTheme.label)
              .backgroundColor(this.isKaomojiCategory() === (index === 1) ? ImeTheme.key : Color.Transparent)
              .onClick(() => this.switchMode(index === 1))
          })
        }.width('60%').constraintSize({ maxWidth: 204 }).padding(2).backgroundColor(ImeTheme.functionKey).borderRadius(16)
      }.width('100%').height(40).padding({ left: 16, right: 16 })
      // HM-X2: ONE scroll container. The old Scroll { Grid() } nested a
      // vertically scrollable Grid inside a vertical Scroll, so every drag had
      // two competing scrollables and the surface shook while moving. Grid
      // itself scrolls vertically; EdgeEffect.None drops the rubber bounce.
      Grid(this.scroller) {
        ForEach(this.items(), (value: string) => {
          GridItem() {
            Text(value).fontSize(`${this.glyphSizeFor()}vp`).fontColor(ImeTheme.label)
              .textAlign(TextAlign.Center).width('100%').height(this.isKaomojiCategory() ? 48 : 44).maxLines(2)
              .minFontSize(this.isKaomojiCategory() ? '9vp' : `${this.glyphSizeFor()}vp`)
              .maxFontSize(this.isKaomojiCategory() ? '14vp' : `${this.glyphSizeFor()}vp`)
              .backgroundColor(this.isKaomojiCategory() ? ImeTheme.key : Color.Transparent).borderRadius(7)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .accessibilityText(`输入 ${value}`)
              .onClick(() => this.editEmoji(value))
          }
        }, (value: string) => `${this.gridKey()}:${value}`)
      }
      // HM-EMOJI (task-54): tab-switch animation — the incoming page slides
      // up and fades in. The ForEach key includes pageEnter so the re-key
      // triggers a fresh transition on every switch.
      .transition(this.reducedMotion ? TransitionEffect.IDENTITY :
        TransitionEffect.OPACITY.combine(TransitionEffect.translate({ y: 12 })))
      .animation({ duration: this.reducedMotion ? 0 : 180, curve: Curve.EaseOut })
      .columnsTemplate('1fr '.repeat(this.columns()).trim())
      .rowsGap(this.isKaomojiCategory() ? 6 : 2).columnsGap(this.isKaomojiCategory() ? 4 : 2).width('100%').layoutWeight(1)
      .onAreaChange((_old: Area, area: Area) => {
        const width = Math.floor(Number(area.width))
        if (width > 0 && width !== this.gridWidth) this.gridWidth = width
      })
      .padding({ left: 16, right: 16 })
      .scrollBar(BarState.Off).edgeEffect(EdgeEffect.None)
      // Bottom bar: fixed return cell | scrolling categories | fixed ⌫.
      // Same colour as the keyboard surface (ImeTheme.keyboard) above it.
      Row({ space: 4 }) {
        EmojiTab({ label: '返回', glyph: '←', back: true, onTap: () => { this.panel = '' } })
        List({ space: 4, scroller: this.tabScroller }) {
          ListItem() {
            EmojiTab({ label: '最近', selected: this.isKaomojiCategory() ? this.faceIndex < 0 : this.category === '最近',
              onTap: () => {
                if (this.isKaomojiCategory()) this.showFace(-1)
                else this.show('最近', 0)
              } })
          }
          if (this.isKaomojiCategory()) {
            ForEach(FACE_TABS, (label: string, index: number) => {
              ListItem() {
                EmojiTab({ label: label, glyph: FACE_MARKS[index], selected: this.faceIndex === index,
                  onTap: () => this.showFace(index) })
              }
            }, (label: string) => label)
          } else {
            ForEach(EMOJI_TABS, (label: string, index: number) => {
              ListItem() {
                EmojiTab({ label: label, selected: this.category === label,
                  onTap: () => this.show(label, index + 1) })
              }
            }, (label: string) => label)
          }
        }.layoutWeight(1).height(44).clip(true)
        .listDirection(Axis.Horizontal).scrollBar(BarState.Off)
        Stack({ alignContent: Alignment.Center }) {
          SymbolGlyph($r('sys.symbol.delete_left')).fontSize('24vp').fontColor([ImeTheme.label])
        }.width(44).height(44).borderRadius(7).accessibilityGroup(true)
          .backgroundColor(Color.Transparent).accessibilityText('退格')
          .onClick(() => this.editEmoji())
      }.width('100%').height(58).padding({ top: 7, bottom: 7, left: 4, right: 4 })
      .backgroundColor(ImeTheme.keyboard)
    }.width('100%').height('100%').constraintSize({ maxHeight: EMOJI_PANEL_MAX_HEIGHT })
    .padding({ bottom: 6 })
    .backgroundColor(ImeTheme.keyboard)
  }
}
