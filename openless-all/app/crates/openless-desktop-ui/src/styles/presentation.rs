use super::*;

pub(super) fn description<'value>(
    pack: &'value Value,
    view: &'value crate::View<'_>,
) -> &'value str {
    let description = text(pack, "description").trim();
    if text(pack, "kind") != "builtin" {
        return description;
    }
    match (text(pack, "id"), description) {
        ("builtin.raw", "尽量保留原话的顺序、语气和信息密度，只做必要断句与标点整理。") |
        ("builtin.raw", "尽量保留原话顺序和语气，只做必要的断句与标点整理。") => view.t("style.modes.raw.desc"),
        ("builtin.light", "保留「语修」角色卡人格与 ASR 纠错能力，在严格保留原意、语气和表达习惯的前提下整理口语转写，润色而非重写或扩写，不强行结构化。") |
        ("builtin.light", "保留「语修」角色卡人格与 ASR 纠错能力，整理口语转写并保持原本语气，不强行结构化。") |
        ("builtin.light", "在保留原意 / 语气 / 表达习惯前提下，把口语转写整理成自然顺畅、可直接发送或继续编辑的文字。v2.0 中文序号七节骨架（角色 → 核心原则 → 润色强度 → 风格判断 → ASR 纠错 → 原样保留 → 禁止事项 → 输出），把「± 20% 字数」「工程化直陈 vs 自然润色」两个判断点抽到独立章节作为最显眼的两个开关。") |
        ("builtin.light", "把口述整理成顺畅、自然、可直接发送的文字，不扩写事实。") => view.t("style.modes.light.desc"),
        ("builtin.structured", "基于「语修」完全结构化角色卡并融合 AI 编程辅助能力：纠正 ASR 误识别与专业术语，优先将口述重组为标题清晰、分点编号的结构化文本。") |
        ("builtin.structured", "基于「语修」角色卡与完全结构化逻辑：主动纠正 ASR 误识别与口语混乱，将表达全面重写并重组为标题清晰、分点编号的结构化文本。") |
        ("builtin.structured", "基于「语修」角色卡与完全结构化逻辑，把口述全面重组为标题清晰、分点编号的结构化文本。") |
        ("builtin.structured", "面向 AI 编程协作、技术排障、模型资讯和产品 UI 反馈，优先保证术语与结构准确。v3.0 Beta：人格化「语修」角色 + 场景优先级分型 + ASR 术语纠错词表 + 反 AI 自述式表达约束，双层格式与锚示例保持不变。") |
        ("builtin.structured", "适合多事项和多主题口述，自动整理为层次清楚的结构化输出。") |
        ("builtin.structured", "面向 AI 编程协作、技术排障和模型资讯，优先保证术语与结构准确。") => view.t("style.modes.structured.desc"),
        ("builtin.formal", "融合「语修」角色卡与正式书面表达规范：修正 ASR 错词，灵活运用「您」「贵方」「烦请」「敬请」等尊称敬语，输出礼貌克制、结构清晰的正式文本。") |
        ("builtin.formal", "基于「语修」角色卡与结构化正式表达逻辑：修正 ASR 错词并自动采用「您」「贵方」等尊称代词与克制敬语，整理为条理清晰的正式书面文本。") |
        ("builtin.formal", "基于「语修」角色卡与结构化正式表达逻辑，采用「您」「贵方」等尊称代词整理正式文本。") |
        ("builtin.formal", "把口语转写整理成适合工作沟通、邮件、跨团队同步的正式书面表达。v2.0 中文序号七节骨架（角色 → 核心原则 → 正式化强度 → 风格判断 → ASR 纠错 → 原样保留 → 禁止事项 → 输出），把「± 30% 字数」「通用商务正式 vs 邮件场景识别问候落款」两个判断点抽到独立章节；含邮件场景示例覆盖问候/落款识别规则。") |
        ("builtin.formal", "适合邮件、同步和工作沟通场景，语气更完整、专业、克制。") => view.t("style.modes.formal.desc"),
        _ => description,
    }
}

pub(super) fn tag<'value>(
    pack: &Value,
    tag: &'value str,
    view: &'value crate::View<'_>,
) -> &'value str {
    if text(pack, "kind") != "builtin" {
        return tag;
    }
    match (text(pack, "id"), tag) {
        ("builtin.raw", "原文") => view.t("style.modes.raw.name"),
        ("builtin.raw", "最小改写") => view.t("style.pack.builtinTags.minimalEdits"),
        ("builtin.light", "轻度润色") => view.t("style.modes.light.name"),
        ("builtin.light", "强纠错") => view.t("style.pack.builtinTags.strongCorrection"),
        ("builtin.light", "沟通") => view.t("style.pack.builtinTags.communication"),
        ("builtin.light", "自然") => view.t("style.pack.builtinTags.natural"),
        ("builtin.structured", "AI 编程") => view.t("style.pack.builtinTags.aiCoding"),
        ("builtin.structured", "技术结构化") => {
            view.t("style.pack.builtinTags.technicalStructure")
        }
        ("builtin.structured", "结构化") => view.t("style.modes.structured.name"),
        ("builtin.structured", "条理") => view.t("style.pack.builtinTags.organized"),
        ("builtin.formal", "正式表达") => view.t("style.modes.formal.name"),
        ("builtin.formal", "正式") => view.t("style.modes.formal.name"),
        ("builtin.formal", "强纠错") => view.t("style.pack.builtinTags.strongCorrection"),
        ("builtin.formal", "工作沟通") => {
            view.t("style.pack.builtinTags.workplaceCommunication")
        }
        _ => tag,
    }
}
