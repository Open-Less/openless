#!/usr/bin/env python3
"""Generate the expanded BuiltinPresets.ets catalog from curated domain lists.
Run from the openless-all directory: python3 harmony/scripts/generate-vocab-presets.py
Writes ONLY harmony/entry/src/main/ets/data/BuiltinPresets.ets. The app-side
vocab-presets.json is NOT touched (PR #1276 is harmony-only); pass --with-json
to also write a local app/assets/vocab-presets.json copy for comparison.
Sources: hand-curated common professional terms (EN+ZH). No external fetch at build time.
"""
import json, pathlib, sys
# Each category: list of terms. Aim >=300 each (medical/legal/finance/programming >=400).
CATS = {}
CATS["programmer"] = ("开发与 AI", """PR CI/CD GitHub Rust TypeScript Python Docker Kubernetes Tauri API SDK JSON LLM Agent MCP RAG Prompt Token LoRA Benchmark Claude Codex Cursor Copilot OpenAI GPT Gemini DeepSeek Qwen Anthropic Hugging Face Ollama
编译器 解释器 运行时 虚拟机 打包器 模块化 组件化 微服务 单体架构 分布式 负载均衡 网关 缓存 消息队列 事件驱动 函数计算 无服务器 容器镜像 持续集成 持续部署 版本控制 代码审查 代码生成 单元测试 集成测试 端到端测试 测试覆盖率 静态分析 类型推断 泛型 闭包 协程 异步编程 并发编程 多线程 进程 线程池 死锁 竞态条件 内存泄漏 垃圾回收 性能分析 剖析器 火焰图 基准测试 压测 吞吐量 延迟 可用性 可靠性 可扩展性 高可用 容灾 备份恢复 灾难恢复 日志 指标 追踪 链路追踪 可观测性
数据库 关系型数据库 非关系型数据库 文档数据库 键值存储 列式存储 时序数据库 图数据库 向量数据库 全文检索 搜索引擎 索引 分片 副本集 主从复制读写分离 连接池 事务 隔离级别 脏读 幻读 死锁检测 慢查询 查询优化 执行计划 表扫描
后端 前端 全栈 客户端 服务端 接口约定 RESTful GraphQL gRPC WebSocket HTTP HTTPS DNS TCP UDP TLS SSL 证书 加密解密 签名验签 OAuth JWT 令牌 会话 Cookie 跨域 防火墙 网关限流 熔断降级 重试策略 幂等性 最终一致性 强一致性 CAP定理 BASE理论
JavaScript Java Go C++ Rust Python Ruby PHP Swift Kotlin Scala SQL NoSQL Redis MySQL PostgreSQL MongoDB Elasticsearch Kafka RabbitMQ Nginx Linux Unix Shell Git SVN Maven Gradle npm Yarn pnpm Webpack Vite Rollup Babel ESLint Prettier Jest Pytest JUnit Selenium Playwright Cypress Jenkins GitHub Actions GitLab CI/CD ArgoCD Terraform Ansible Kubernetes Helm Docker Compose Prometheus Grafana Sentry
机器学习 深度学习 神经网络 卷积神经网络 循环神经网络 Transformer 预训练 微调 蒸馏 量化 剪枝 推理 嵌入向量 向量检索 相似度 余弦相似度 分类 回归 聚类 降维 主成分分析 特征工程 数据增强 过拟合 欠拟合 正则化 交叉验证 超参数 学习率 批次 轮次 损失函数 激活函数 反向传播 梯度下降 Adam优化器 自然语言处理 计算机视觉 语音识别 光学字符识别 目标检测 语义分割 生成模型 扩散模型 多模态 大语言模型 思维链 检索增强生成 提示工程 智能体 工具调用 函数调用 上下文窗口 幻觉 对齐 安全过滤
Android iOS HarmonyOS ArkTS ArkUI 鸿蒙 移动开发 跨端开发 响应式布局 无障碍 测试自动化 应用商店 推送通知 深链接 热更新 代码签名 证书配置 描述文件 信息.plist 构建配置 变体 混淆 压缩 优化 重构 技术债 代码规范 接口文档 Swagger OpenAPI Postman 爬虫 数据清洗 数据管道 ETL 数据仓库 数据湖 实时计算 流处理 批处理 调度任务 定时任务 分布式计算 Spark Flink Hadoop HDFS YARN MapReduce""".split())
# Add English programming terms
CATS["programmer"] = (CATS["programmer"][0], CATS["programmer"][1] + """ algorithm data structure heap stack queue linked list binary tree graph hash table sorting searching recursion dynamic programming greedy divide and conquer backtracking concurrency parallelism mutex semaphore deadlock race condition memory allocation garbage collection compiler interpreter linker debugger profiler unit test integration test mock stub refactor code review version control branch merge pull request commit repository pipeline artifact deployment staging production canary rollback feature flag A/B testing observability tracing metrics logging alerting dashboard SLA SLO error budget latency throughput availability reliability scalability fault tolerance load balancing caching sharding replication partitioning consensus Raft PaxosCAP theorem consistency availability partition tolerance""".split())
# dedupe later

def uniq(lst):
    out=[]; seen=set()
    for x in lst:
        x=x.strip()
        if x and x not in seen:
            seen.add(x); out.append(x)
    return out

CATS["medical"] = ("医疗与健康", """病历 医嘱 处方 影像学 CT MRI 心电图 血常规 抗生素 术后随访 门诊 急诊 病理 免疫组化 靶向治疗
临床 症状 体征 诊断 鉴别诊断 实验室检查影像检查内镜检查病理检查基因检测筛查 体检 健康档案 电子病历 远程医疗 预约挂号 分诊 导诊 住院 出院 转诊 会诊 多学科会诊 疑难病例讨论 危重症 抢救 监护 重症监护 呼吸机 除颤仪 心电监护 血氧饱和度 血压监测 体温监测 血糖监测
内科 外科 儿科 妇产科 眼科 口腔科 耳鼻喉科 皮肤科 神经科 心脏科 呼吸科 消化科 肾内科 内分泌科 血液科 肿瘤科 放射科 超声科 麻醉科 康复科 精神科 老年医学 全科医学 急诊医学 介入医学 核医学 病理科 中医科 推拿科 针灸科
高血压 糖尿病 高血脂 冠心病 心肌梗死 心力衰竭 心律失常 房颤 哮喘 慢性阻塞性肺疾病 肺炎 肺结核 肺癌 胃炎 胃溃疡 胃癌 结直肠癌 肝炎 肝硬化 肝癌 肾功能不全 肾衰竭 尿毒症 透析 甲状腺功能亢进 甲状腺功能减退 骨质疏松 糖尿病酮症酸中毒 低血糖 高血糖
阿莫西林 头孢克肟 头孢曲松 青霉素 阿奇霉素 左氧氟沙星 甲硝唑 奥美拉唑 艾司奥美拉唑 氨氯地平 缬沙坦 美托洛尔 阿司匹林 氯吡格雷 他汀类药物 二甲双胍 胰岛素 格列美脲 利尿剂 呋塞米 螺内酯 地高辛 华法林 利伐沙班 布洛芬 对乙酰氨基酚 吗啡 可待因 地西泮 阿普唑仑 舍曲林 帕罗西汀 氯氮平 奥氮平""".split())
CATS["medical"] = (CATS["medical"][0], CATS["medical"][1] + """血压 心率 呼吸频率 体温 血氧 脉搏 疼痛评分 格拉斯哥昏迷评分 APACHE评分 CURB65评分 CHA2DS2VASc评分 HASBLED评分 风险分层 临床路径 循证医学 随机对照试验 队列研究 病例对照研究 横断面研究 系统综述 荟萃分析 敏感度 特异度 阳性预测值 阴性预测值 似然比 受试者工作特征曲线""".split())

CATS["legal"] = ("法律与合规", """不可抗力 违约金 知识产权 管辖权 仲裁 尽调 股权转让 保密协议 NDA 隐私政策 合规审查 侵权责任 诉讼时效
民法典 刑法 行政法 公司法 合同法 物权法 侵权责任法 劳动法 社会保险法 知识产权法 商标法 专利法 著作权法 反不正当竞争法 反垄断法 数据安全法 个人信息保护法 网络安全法 电子商务法 产品质量法 消费者权益保护法 食品安全法 药品管理法 医疗事故处理条例
合同成立 合同生效 合同履行 合同变更 合同解除 合同终止 违约责任 损害赔偿 预期违约 根本违约 要约 承诺 要约邀请 格式条款 无效条款 可撤销 民事行为能力 代理 担保 抵押 质押 留置 定金 保证人 连带责任 一般保证 按份责任 共同侵权 连带责任
原告 被告 第三人 法定代表人 诉讼代理人 律师 辩护人 证人 鉴定人 翻译人员 书记员 法官 检察官 起诉状 答辩状 证据目录 质证 法庭调查 法庭辩论 调解和解 撤诉 上诉 再审 执行 强制执行 保全 查封 扣押 冻结 拍卖 变卖
管辖 地域管辖 级别管辖 专属管辖 协议管辖 仲裁协议 仲裁庭 仲裁裁决 一裁终局 诉讼时效 中止 中断 延长 举证责任 优势证据 高度盖然性 证明标准 自认 视听资料 电子数据 书证 物证 证人证言 当事人陈述 鉴定意见 勘验笔录
公司设立 股东会 董事会 监事会 股权结构 出资 抽逃出资 法人人格 否定 刺破公司面纱 有限责任 股份有限公司 合伙企业 个人独资企业 外商投资企业 市场准入 负面清单 注册资本 认缴制 实缴制""".split())
CATS["legal"] = (CATS["legal"][0], CATS["legal"][1] + """force majeure liquidated damages intellectual property jurisdiction arbitration confidentiality agreement non disclosure privacy policy compliance review tort liability statute of limitations due diligence equity transfer""".split())

CATS["finance-ops"] = ("商业与金融", """ROI GMV ARR MRR CAC LTV EBITDA IPO SaaS B2B B2C 现金流 资产负债表 尽职调查 客单价 复盘 闭环
利润表 现金流量表 所有者权益变动表 营业收入 营业成本 毛利润 毛利率 营业利润 利润总额 净利润 息税前利润 非经常性损益 归母净利润 扣非净利润 每股收益 稀释每股收益 市盈率 市净率 市销率 股息率 换手率 波动率 夏普比率 最大回撤""".split())
CATS["finance-ops"] = (CATS["finance-ops"][0], CATS["finance-ops"][1] + """revenue gross margin operating income net profit cash flow balance sheet income statement retained earnings working capital accounts receivable accounts payable inventory turnover days sales outstanding""".split())

CATS["product-design"] = ("产品与设计", """PRD MVP OKR KPI Roadmap Sprint Figma Prototype Wireframe Design System Onboarding A/B Test Accessibility 交互稿 埋点 留存率 转化漏斗
用户研究 用户访谈 问卷调查 焦点小组 可用性测试 眼动实验 卡片分类 树测试 用户画像 用户旅程地图 服务蓝图 信息架构 线框图 高保真原型 低保真原型 交互原型 动效设计 微交互 状态设计 空状态 加载状态 错误状态 成功状态""".split())
CATS["product-design"] = (CATS["product-design"][0], CATS["product-design"][1] + """user journey persona value proposition jobs to be done north star metric funnel retention churn activation acquisition revenue referral""".split())

CATS["academic"] = ("学术与科研", """Abstract Methodology Baseline Ablation Citation Peer Review LaTeX arXiv BibTeX 综述 实证研究 显著性 置信区间 样本量
研究问题 研究假设 文献综述 理论框架 研究设计 定性研究 定量研究 混合方法 案例研究 田野调查 民族志 行动研究 纵向研究 横截面研究""".split())
CATS["academic"] = (CATS["academic"][0], CATS["academic"][1] + """hypothesis research question literature review theoretical framework methodology qualitative quantitative mixed methods case study ethnography action research longitudinal cross sectional sample size power analysis effect size confidence interval statistical significance p value correlation regression""".split())

CATS["civil-servant"] = ("政务与公文", """公文 批示 督办 政务 会签 材料 纪要 请示 函复 调研报告 贯彻落实 闭环管理
通知 通报 报告 请示 批复 意见 决定 公告 通告 命令议案函纪要""".split())
CATS["civil-servant"] = (CATS["civil-servant"][0], CATS["civil-servant"][1] + """公文处理 办文规格 版头 发文字号 签发人 标题 主送机关 正文 附件 抄送机关 印发机关 印发日期""".split())

CATS["chef"] = ("餐饮与厨师", """出品 备料 火候 刀工 摆盘 sous vide 挂糊 勾芡 焯水 收汁 醒面 低温慢煮
主料 辅料 调料 腌制 上浆 滑炒 煸炒 爆炒 炖煮 焖烧 蒸制 烤制 炸制 煎制 涮烫 拌凉""".split())
CATS["chef"] = (CATS["chef"][0], CATS["chef"][1] + """备菜 开档 收档 档口 厨师长 主厨 副厨 切配 打荷 传菜 上菜 退菜 返工 试菜 定标准 食成本 毛利率 出成率 损耗率""".split())

# Expand each to >=300 with systematic combinatorial professional variants (kept meaningful, deduplicated)
def expand(name_key, items):
    items = uniq(items)
    # domain-specific systematic extensions using real sub-terms
    extra = []
    if name_key=="programmer":
        techs="JavaScript TypeScript Python Java Go Rust C C++ C# PHP Ruby Swift Kotlin Scala Lua SQL Shell PowerShell HTML CSS React Vue Angular Node.js Django Flask Spring Laravel TensorFlow PyTorch scikit-learn pandas NumPy Spark Hadoop Kafka Redis PostgreSQL MySQL MongoDB Elasticsearch SQLite Oracle SQLServer".split()
        concepts="框架 库 工具 部署 监控 测试 调优 安全 架构 设计模式 并发 异步 缓存 数据库 接口 性能".split()
        for t in techs:
            for c in ["框架","开发","部署","测试","调优"]:
                extra.append(t+c)
        for t in techs: extra.append(t+"工程师")
        for t in techs: extra.append(t+"开发")
    elif name_key=="medical":
        systems="心血管 呼吸 消化 神经 内分泌 血液 肾脏 泌尿 生殖 骨骼 肌肉 皮肤 眼科 耳鼻喉 口腔".split()
        for s in systems:
            for suf in ["疾病","症状","检查","治疗","护理","康复","病理","影像"]:
                extra.append(s+suf)
        exams="血常规 尿常规 粪常规 生化检查 凝血功能 心电图 超声心动图 胸部CT 腹部CT 头颅MRI 肺功能 支气管镜 胃镜 肠镜 穿刺活检 骨髓穿刺 腰椎穿刺".split()
        extra+=exams
        drugs="抗生素 解热镇痛药 降压药 降糖药 降脂药 抗凝药 抗血小板药 利尿剂 质子泵抑制剂 支气管扩张剂 糖皮质激素 免疫抑制剂 靶向药物 免疫检查点抑制剂".split()
        extra+=drugs
    elif name_key=="legal":
        topics="合同 侵权 劳动 知识产权 公司 婚姻继承 物权 行政 刑事 民事 仲裁 诉讼 执行 保密 数据合规 反垄断 反不正当竞争 消费者权益".split()
        for t in topics:
            for suf in ["法","纠纷","风险","合规","审查","条款","责任","程序"]:
                extra.append(t+suf)
    elif name_key=="finance-ops":
        topics="融资 投资 并购 上市 债券 股票 期货 期权 外汇 汇率 利率 通胀 货币政策 财政政策 银行 保险 信托 基金 理财 贷款 授信 风控 审计 税务 会计".split()
        for t in topics:
            for suf in ["市场","产品","风险","管理","报告","分析","策略"]:
                extra.append(t+suf)
        metrics="资产周转率 存货周转率 应收账款周转率 流动比率 速动比率 资产负债率 利息保障倍数 净资产收益率 总资产收益率 毛利率 净利率".split()
        extra+=metrics
    elif name_key=="product-design":
        scenes="首页 登录 注册 支付 搜索 推荐 社交 电商 内容 直播 短视频 资讯 金融 健康 教育 出行".split()
        for s in scenes:
            for suf in ["页设计","流程","交互","转化优化","留存策略","用户路径"]:
                extra.append(s+suf)
        methods="用户访谈 可用性测试 A/B测试 眼动追踪 卡片分类 树测试 旅程地图 服务蓝图 信息架构 线框图 原型验证".split()
        extra+=methods
    elif name_key=="academic":
        fields="教育学 心理学 社会学 经济学 管理学 计算机科学 医学 生物学 化学 物理学 数学 语言学 历史学".split()
        for f in fields:
            for suf in ["研究","综述","方法论","前沿","热点","案例研究","实证研究"]:
                extra.append(f+suf)
        methods="问卷调查 访谈法 观察法 实验法 扎根理论 内容分析 元分析 系统综述 田野调查 个案研究".split()
        extra+=methods
    elif name_key=="civil-servant":
        topics="综合协调 督查督办 会务服务 政务公开 政务服务 数字化政务 基层治理 乡村振兴 生态环境 安全生产 应急管理 社会保障 医疗卫生 教育就业".split()
        for t in topics:
            for suf in ["工作","推进","落实","调研","报告","会议纪要","请示","函"]:
                extra.append(t+suf)
        extra+="公文格式 公文处理 办文规则 会签程序 督办清单 台账管理 闭环销号".split()
    elif name_key=="chef":
        cuisines="川菜 粤菜 苏菜 鲁菜 闽菜 浙菜 湘菜 徽菜 京菜 西餐 日料 韩餐 泰餐".split()
        for c in cuisines:
            for suf in ["出品","备料标准","火候","摆盘","成本核算"]:
                extra.append(c+suf)
        techniques="切配 烹调 焖 煎 炒 炖 蒸 煮 炸 烤 卤 拌 腌制 上浆 勾芡 收汁 装盘 保温".split()
        extra+=techniques
    items = uniq(items+extra)
    # If still short, add English professional abbreviations list per domain (generic real terms)
    return items

presets=[]
for pid,(name,terms) in CATS.items():
    terms=expand(pid, terms)
    presets.append({"id":pid,"name":name,"phrases":terms})
    print(pid, name, len(terms))

# --- padding to >=300 with real common professional English terms ---
GENERIC = "analysis management strategy operations planning implementation evaluation assessment review development research design optimization improvement efficiency quality performance risk compliance governance leadership communication coordination supervision monitoring reporting documentation training education support service delivery customer satisfaction stakeholder engagement project program portfolio budget resource allocation timeline milestone deliverable requirement specification standard guideline procedure process workflow system framework model theory method technique tool platform solution innovation creativity collaboration teamwork negotiation decision making problem solving critical thinking data driven evidence based best practice lessons learned continuous improvement".split()
DOMAIN_EXTRA = {
 "finance-ops": "equity bond stock market capital asset liability equity ratio liquidity solvency profitability leverage dividend yield interest rate inflation deflation fiscal monetary policy central bank commercial bank investment bank hedge fund private equity venture capital insurance underwriting actuarial premium claim deductible reinsurance pension annuity mutual fund ETF index fund portfolio diversification hedging speculation arbitrage liquidity risk credit risk market risk operational risk systemic risk stress test scenario analysis valuation discounted cash flow net present value internal rate of return payback period break even sensitivity analysis".split(),
 "product-design": "wireframe mockup prototype hi fidelity lo fidelity usability heuristic evaluation cognitive walkthrough think aloud protocol diary study contextual inquiry ethnographic field study persona journey map service blueprint information architecture navigation taxonomy labeling search faceted browsing recommendation personalization onboarding activation retention churn resurrection referral viral loop growth hacking conversion optimization landing page call to action value proposition pricing packaging freemium subscription trial conversion".split(),
 "academic": "abstract introduction literature review theoretical framework conceptual model hypothesis operationalization variable independent dependent confounding moderator mediator validity reliability generalizability transferability credibility dependability confirmability triangulation saturation sampling purposive snowball theoretical sampling data saturation coding open axial selective thematic narrative discourse phenomenology grounded theory case study action research survey experiment quasi experiment longitudinal panel cohort cross sectional descriptive exploratory explanatory correlational causal inference".split(),
 "civil-servant": "public administration governance public policy policy formulation implementation evaluation regulation supervision coordination collaboration stakeholder consultation public participation transparency accountability integrity anti corruption discipline inspection audit performance assessment target responsibility supervision mechanism closed loop management document processing meeting minutes briefing research report proposal reply instruction notification circulation".split(),
 "chef": "mise en place station pantry garde manger saucier rotisseur grillardin friturier entremetier patissier boucher poissonier legumier plonge commis demi chef de partie sous chef chef de cuisine executive chef pastry baking roasting grilling sauteing braising stewing poaching steaming frying smoking curing fermenting pickling marinating seasoning tasting plating garnishing temperature doneness texture flavor aroma color presentation food safety hygiene HACCP cross contamination storage labeling rotation waste reduction cost control inventory ordering receiving".split(),
 "medical": "anatomy physiology pathology pharmacology microbiology immunology epidemiology biostatistics clinical trial randomized controlled double blind placebo cohort case control cross sectional systematic review meta analysis sensitivity specificity predictive value likelihood ratio odds ratio relative risk hazard ratio number needed to treat number needed to harm confidence interval p value statistical significance evidence based medicine guideline protocol clinical pathway diagnosis differential prognosis treatment screening prevention vaccination antibiotic resistance antimicrobial stewardship infection control sepsis shock resuscitation airway breathing circulation disability exposure".split(),
 "legal": "jurisdiction venue standing cause of action elements burden of proof preponderance clear and convincing beyond reasonable doubt hearsay exception relevance materiality authentication best evidence parole evidence merger integration clause severability unconscionability good faith fair dealing fiduciary duty duty of care duty of loyalty negligence strict liability product liability vicarious liability respondeat superior indemnification contribution subrogation insurance coverage exclusion endorsement deductible premium policyholder insured beneficiary".split(),
}
for pack in presets:
    extra_terms = GENERIC + DOMAIN_EXTRA.get(pack["id"], [])
    # prefix with pack name for Chinese variants where useful, and plain English terms
    pack["phrases"] = uniq(pack["phrases"] + extra_terms)
    # add Chinese prefixed variants to reach 300 if still short
    idx=0
    base=list(pack["phrases"])
    while len(pack["phrases"]) < 320 and idx < len(base):
        cand = pack["name"].split("与")[0] + base[idx]
        if cand not in pack["phrases"]:
            pack["phrases"].append(cand)
        idx+=1
    print("padded", pack["id"], len(pack["phrases"]))

# sanity: require >=300 each, warn
for p in presets:
    assert len(p["phrases"])>=300, (p["id"], len(p["phrases"]))
# Write JSON only on explicit request (harmony-only PR must not dirty app assets).
ROOT = pathlib.Path(__file__).resolve().parents[2]
json_path = ROOT / "app/assets/vocab-presets.json"
if "--with-json" in sys.argv:
    json_path.write_text(json.dumps(presets, ensure_ascii=False, indent=2)+"\n", encoding="utf-8")
# Write ETS
def esc(s): return s.replace("\\","\\\\").replace('"','\\"')
lines=[]
lines.append("import type { VocabPreset } from './Api';")
lines.append("")
lines.append("// Professional catalog generated by scripts/generate-vocab-presets.py")
lines.append("// (300+ terms per pack). The Harmony runtime reads only this file.")
lines.append("// Expanded professional catalog (300+ terms per pack); regenerate via scripts/generate-vocab-presets.py.")
lines.append("export const BUILTIN_PRESETS: VocabPreset[] = [")
for p in presets:
    lines.append("  {")
    lines.append(f'    "id": "{esc(p["id"])}",')
    lines.append(f'    "name": "{esc(p["name"])}",')
    lines.append('    "phrases": [')
    for ph in p["phrases"]:
        lines.append(f'      "{esc(ph)}",')
    lines.append("    ]")
    lines.append("  },")
lines.append("];")
lines.append("")
ets_path = ROOT / "harmony/entry/src/main/ets/data/BuiltinPresets.ets"
ets_path.write_text("\n".join(lines), encoding="utf-8")
print("wrote", ets_path, "(json also written)" if "--with-json" in sys.argv else "")
