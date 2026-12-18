// Upstream open-source vocabulary catalog (metadata only — no word lists).
//
// The professional word lists themselves are NOT shipped in the app binary.
// Each entry only records where the list lives upstream; when the user taps
// “整库添加”, UpstreamVocabFetcher downloads the raw text from that URL,
// parses it (rime-yaml / thuocl-txt / tsv), and stores a local copy.
//
// Sources (all verified reachable):
// - iDvel/rime-ice ........ Rime 词库（others / 8105 / 41448）
// - thunlp/THUOCL ......... 清华开放式中文词库（IT / law / medical / caijing）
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
    description: '计算机/IT 常用词与缩写，按需拉取后截取前 2000 条',
    sourceProject: 'iDvel/rime-ice',
    url: 'https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/others.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'medical',
    name: '医疗与健康',
    description: 'THUOCL 医疗词库（诊断、科室、用药等）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_medical.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'legal',
    name: '法律与合规',
    description: 'THUOCL 法律词库（法条、诉讼、合同术语）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_law.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'finance-ops',
    name: '商业与金融',
    description: 'THUOCL 财经词库（市场、金融、商业术语）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_caijing.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'it-thuocl',
    name: 'IT 互联网',
    description: 'THUOCL IT 词库（互联网与信息技术术语）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_IT.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'product-design',
    name: '通用规范汉字表 8105',
    description: 'rime-ice《通用规范汉字表》8105 常用字，适合补齐生僻字词输入',
    sourceProject: 'iDvel/rime-ice',
    url: 'https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/8105.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'academic',
    name: '41448 大字表',
    description: 'rime-ice 41448 字表（全量大字表），按需拉取后截取前 2000 条',
    sourceProject: 'iDvel/rime-ice',
    url: 'https://raw.githubusercontent.com/iDvel/rime-ice/main/cn_dicts/41448.dict.yaml',
    format: 'rime-yaml'
  },
  {
    id: 'civil-servant',
    name: '政务与公文（财经词库）',
    description: 'THUOCL 财经词库中的政务/经济类常用词',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_caijing.txt',
    format: 'thuocl-txt'
  },
  {
    id: 'chef',
    name: '餐饮美食',
    description: 'THUOCL 美食词库（菜品、烹饪、食材术语）',
    sourceProject: 'thunlp/THUOCL',
    url: 'https://raw.githubusercontent.com/thunlp/THUOCL/master/data/THUOCL_food.txt',
    format: 'thuocl-txt'
  }
];
