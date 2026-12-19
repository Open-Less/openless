// Upstream open-source vocabulary catalog (metadata only — no word lists).
//
// The professional word lists themselves are NOT shipped in the app binary.
// Each entry only records where the list lives upstream; when the user taps
// “整库添加”, UpstreamVocabFetcher downloads the raw text from that URL,
// parses it (rime-yaml / thuocl-txt / tsv), and stores a local copy capped at
// MAX_UPSTREAM_WORDS.
//
// Sources (all verified reachable and below MAX_UPSTREAM_BYTES):
// - iDvel/rime-ice ............... Rime 词库（others / 8105 / 41448）
// - thunlp/THUOCL ................ 清华开放式中文词库（IT / 法律 / 医学 / 财经 /
//                                  汽车 / 美食 / 动物 / 地名 / 历史名人 / 成语 / 诗词）
// - Cheng6774/Rime ............... 搜狗细胞词库整理（生物 / 化学 / 医学 / 计算机 /
//                                  金融 / 股票 / 地质 / 船舶 / 网络热词 / 动漫 /
//                                  游戏 / 诗词 / 历史 / 音乐 / 影视 / 购物 / 地名）
// - Bambooin/rimerc .............. Rime 搜狗扩展细胞词库（网络 / MOBA / 网站）
//
// JSON/YAML header lines and structural markers are skipped by the shared
// parser; profile domains are applied locally and can be removed as whole packs.
export type UpstreamVocabFormat = 'rime-yaml' | 'thuocl-txt' | 'tsv';

export interface UpstreamVocabSource {
  id: string;
  name: string;
  description: string;
  /** Upstream open-source project, e.g. 'iDvel/rime-ice' or 'thunlp/THUOCL'. */
  sourceProject: string;
  /** Raw upstream download URL (https, raw.githubusercontent.com). */
  url: string;
  format: UpstreamVocabFormat;
}

export const UPSTREAM_VOCAB_CATALOG: UpstreamVocabSource[] = [
  {
    id: 'programmer',
    name: '开发与 AI（rime-ice 杂项）',
    description: '计算机/IT 常用词与缩写，含开发、AI 与工程实践术语',
    sourceProject: 'iDvel/rime-ice',
    url: 'https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/others.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'it-thuocl',
    name: '计算机与 IT（THUOCL）',
    description: 'THUOCL IT 词库（互联网、软件与信息技术术语）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_IT.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'software-engineering',
    name: '软件与计算机术语（搜狗）',
    description: '计算机硬件、软件工程、网络与编程术语',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/c_computer.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'medical',
    name: '医疗与健康（THUOCL）',
    description: 'THUOCL 医疗词库（诊断、科室、用药等）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_medical.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'medical-encyclopedia',
    name: '医学百科与临床（搜狗）',
    description: '中西医、临床、解剖与药物学专业词汇',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/c_medicine.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'legal',
    name: '法律与合规（THUOCL）',
    description: 'THUOCL 法律词库（法条、诉讼、合同术语）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_law.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'finance-ops',
    name: '商业与金融（THUOCL 财经）',
    description: 'THUOCL 财经词库（市场、金融、商业术语）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_caijing.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'finance-securities',
    name: '银行与金融（搜狗）',
    description: '银行、保险、证券与公司金融术语',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/c_finance.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'stock-fund',
    name: '股票与基金（搜狗）',
    description: '股票、基金、证券行情与市场监管术语',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/c_stock.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'engineering-geology',
    name: '建筑工程与地质勘察（搜狗）',
    description: '工程地质、岩土勘察、地基基础与水文地质术语',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/c_geology.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'shipbuilding-port',
    name: '船舶与港口工程（搜狗）',
    description: '船舶制造、海运、港口航道与机电工程术语',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/c_ship.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'chemistry',
    name: '化学化工（搜狗）',
    description: '无机/有机化学、分析化学与化工工艺词汇',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/c_chemistry.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'botany',
    name: '生物与植物学（搜狗）',
    description: '植物分类、生态、动植物学与生物学名词',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/c_botany.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'animal',
    name: '动物与宠物（THUOCL）',
    description: 'THUOCL 动物词库（常见动物、宠物与生物名称）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_animal.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'car',
    name: '汽车与出行（THUOCL）',
    description: 'THUOCL 汽车词库（品牌、车型、零部件与交通术语）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_car.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'place-names',
    name: '地名与行政区划（THUOCL）',
    description: 'THUOCL 地名库（省市区县、山川与地理名称）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_diming.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'place-extra',
    name: '地名与旅游（搜狗）',
    description: '国内外地名、景点与旅游出行常用词',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.place.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'chengyu',
    name: '成语典故（THUOCL）',
    description: 'THUOCL 成语词库（成语、典故与四字格）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_chengyu.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'poem',
    name: '古诗词（THUOCL）',
    description: 'THUOCL 诗词词库（唐诗宋词与古典诗句）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_poem.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'poetry-extra',
    name: '诗词曲赋（搜狗）',
    description: '诗词名句、曲赋与古典文学常用语',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.poetry.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'historical-figures',
    name: '历史名人（THUOCL）',
    description: 'THUOCL 历史名人词库（人物、朝代与历史事件）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_lishimingren.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'history-culture',
    name: '历史与文化（搜狗）',
    description: '中外历史、典故、制度与文化常识词汇',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.history.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'anime',
    name: '动漫与二次元（搜狗）',
    description: '动漫作品、角色、声优与二次元常用词',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.anime.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'games',
    name: '游戏术语（搜狗）',
    description: '单机、网游、电竞与游戏机制常用词',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.game.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'moba',
    name: 'MOBA 与电竞（rimerc）',
    description: 'MOBA 英雄、装备、战术与电竞赛事词汇',
    sourceProject: 'Bambooin/rimerc',
    url: 'https://raw.githubusercontent.com/Bambooin/rimerc/master/luna_pinyin/luna_pinyin.moba.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'internet-slang',
    name: '网络流行语与热词（搜狗）',
    description: '网络热梗、流行语与新词热词',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/c_popular.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'internet-chat',
    name: '网络聊天与日常用语（rime-ice 扩展）',
    description: '即时通讯、寒暄与日常口语表达',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.chat.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'internet-net',
    name: '网络与站点（rimerc）',
    description: '互联网产品、网站平台与网络服务名词',
    sourceProject: 'Bambooin/rimerc',
    url: 'https://raw.githubusercontent.com/Bambooin/rimerc/master/luna_pinyin/luna_pinyin.net.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'website',
    name: '网站与平台名称（rimerc）',
    description: '常见网站、应用平台与互联网品牌名称',
    sourceProject: 'Bambooin/rimerc',
    url: 'https://raw.githubusercontent.com/Bambooin/rimerc/master/luna_pinyin/luna_pinyin.website.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'music',
    name: '音乐与乐器（搜狗）',
    description: '乐理、乐器、曲风与音乐人常用词',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.music.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'movie',
    name: '影视与电影（搜狗）',
    description: '电影、电视剧、导演演员与影视工业词汇',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.movie.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'shopping',
    name: '电商与购物（搜狗）',
    description: '电商品类、营销促销与购物常用词',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.shopping.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'chef',
    name: '餐饮美食（THUOCL）',
    description: 'THUOCL 美食词库（菜品、烹饪、食材术语）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_food.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'english',
    name: '英语词汇（rime-ice 英文扩展）',
    description: '常见英文单词与中文释义对应的写作词汇',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.english.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'cn-en',
    name: '中英混输术语（rime-ice）',
    description: '中英混输常见专业缩写、品牌与术语',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.cn_en.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'chinese-dictionary',
    name: '汉语大词典（rime-ice 扩展）',
    description: '汉语大词典词条，补齐书面语与成语典故',
    sourceProject: 'Cheng6774/Rime',
    url: 'https://raw.githubusercontent.com/Cheng6774/Rime/master/luna_pinyin.hanyu.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'product-design',
    name: '通用规范汉字 8105（rime-ice）',
    description: 'rime-ice《通用规范汉字表》8105 常用字，适合补齐生僻字词输入',
    sourceProject: 'iDvel/rime-ice',
    url: 'https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/8105.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'academic',
    name: '41448 大字表（rime-ice）',
    description: 'rime-ice 41448 字表（全量大字表），按需拉取后截取前 2000 条',
    sourceProject: 'iDvel/rime-ice',
    url: 'https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/41448.dict.yaml',
    format: 'rime-yaml'
  }
];
