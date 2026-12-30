use super::*;

// Fixed OLX counts, not a device corpus. Include competing segmentations,
// frequent single characters, rare whole phrases and alternate readings.
#[test]
fn daily_replay() {
    let d = Dictionary::new(vec![fixture(
        Kind::Pinyin,
        &[
            ("ni", "你", 80_000_000),
            ("hao", "好", 70_000_000),
            ("ni hao", "你好", 900_000),
            ("ni hao", "拟好", 1200),
            ("wo de", "我的", 900_000),
            ("wo", "我", 100_000_000),
            ("de", "的", 200_000_000),
            ("xi an", "西安", 300_000),
            ("xian", "先", 500_000),
            ("xian", "县", 90_000),
            ("chang an", "长安", 200_000),
            ("chang an", "常安", 1200),
            ("fang an", "方案", 600_000),
            ("fan gan", "反感", 120_000),
            ("yin hang", "银行", 500_000),
            ("xing", "行", 900_000),
            ("chong qing", "重庆", 400_000),
            ("zhong yao", "重要", 600_000),
            ("zhong yao", "中药", 60_000),
            ("yin yue", "音乐", 500_000),
            ("kuai le", "快乐", 500_000),
            ("xie xie", "谢谢", 800_000),
            ("zai jian", "再见", 650_000),
            ("zai jian", "在建", 70_000),
            ("jin tian", "今天", 8_000_000),
            ("ming tian", "明天", 6_000_000),
            ("tian qi", "天气", 3_000_000),
            ("zhen hao", "真好", 800_000),
            ("jin tian tian qi", "津天天气", 4),
            ("ming tian jian", "明天剑", 3),
            ("jian", "见", 12_000_000),
            ("wan shang", "晚上", 4_000_000),
            ("chi fan", "吃饭", 2_000_000),
            ("yi qi", "一起", 5_000_000),
            ("yi qi chi fan", "仪器吃饭", 2),
            ("xia ban", "下班", 1_500_000),
            ("hui jia", "回家", 2_000_000),
            ("xia ban hui jia", "下半回家", 6),
            ("bei jing", "北京", 7_000_000),
            ("da xue", "大学", 3_000_000),
            ("bei jing da xue", "北京大学", 500_000),
            ("shi jian", "时间", 300_000),
            ("shi", "是", 200_000_000),
            ("jian", "件", 10_000_000),
        ],
    )]);
    let cases = [
        ("nihao", "你好"),
        ("wode", "我的"),
        ("xian", "先"),
        ("xi'an", "西安"),
        ("changan", "长安"),
        ("fangan", "方案"),
        ("fan'gan", "反感"),
        ("yinhang", "银行"),
        ("xing", "行"),
        ("chongqing", "重庆"),
        ("zhongyao", "重要"),
        ("yinyue", "音乐"),
        ("kuaile", "快乐"),
        ("xiexie", "谢谢"),
        ("zaijian", "再见"),
        ("shijian", "时间"),
        ("beijingdaxue", "北京大学"),
        ("jintiantianqizhenhao", "今天天气真好"),
        ("mingtianjian", "明天见"),
        ("wanshangyiqichifan", "晚上一起吃饭"),
        ("xiabanhuijia", "下班回家"),
        ("jintianxiabanhuijia", "今天下班回家"),
        ("nh", "你好"),
        ("bj", "北京"),
        ("yh", "银行"),
        ("sj", "时间"),
        ("64426", "你好"),
        ("9633", "我的"),
        ("943943", "谢谢"),
        ("2345464", "北京"),
    ];
    let (mut first, mut five) = (0, 0);
    for (raw, expected) in cases {
        let mode = if raw.as_bytes()[0].is_ascii_digit() {
            Mode::Nine
        } else {
            FULL
        };
        let reply = query(&d, raw, mode);
        let pos = reply
            .choices
            .iter()
            .position(|c| c.bytes.end == raw.len() && c.text == expected);
        first += usize::from(pos == Some(0));
        five += usize::from(pos.is_some_and(|i| i < 5));
        if pos != Some(0) {
            eprintln!(
                "{raw} expected={expected} index={pos:?} top={:?}",
                reply.choices.first().map(|c| &c.text)
            );
        }
    }
    eprintln!(
        "daily: top1={first}/{} top5={five}/{}",
        cases.len(),
        cases.len()
    );
    assert_eq!((first, five), (cases.len(), cases.len()));
}
