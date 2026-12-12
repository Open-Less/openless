# 第二十二批：移动 Rime 上游资产与整句评分

基线 `3652f71b`，`feat/ime-tx-foundation`，继续 PR #1544；只推送 `fork`。
仅 Android / 鸿蒙；实验总开关仍默认关闭，旧 IME 的 schema / 用户词典与 iOS 不变。
不修改 `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets`。

## 锁定来源与许可证

所有模型、Emoji 映射、官方双拼 schema 均下载到 `$OPENLESS_CACHE_ROOT`（默认
`/data-win/openless-cache`），不进入 Git。`ime-assets.py` 每次复用缓存也重新检查 SHA-256；移动构建的所有上游 archive（含既有 Ice、essay、Boost 等）也补齐 SHA-256 锁定；
大模型流式计算摘要，不整份读入 Python 内存。输出拒绝位于 Git checkout 内。
`build-mobile-rime.py` 仅在外部 cache 编译，Android `--stage` 的目标是生成的打包目录。
资产附带 `rime-upstreams.lock.json`（来源与摘要）、上游 LICENSE / AUTHORS / NOTICE。
完整逐文件摘要以构建脚本为准。

| 组件 | 固定来源 | 许可 |
| --- | --- | --- |
| octagram | `lotem/librime-octagram@57d18b9f58e5284bd891d559f6bdd16cf60341e9`，archive SHA-256 `7b9c77bcf17566b64204791b72cdb1b4471e22efec5eef9b79ca764ab99a1576` | BSD-3-Clause |
| 万象 LTS 简体 gram | `amzxyz/rime-wanxiang-data/releases/download/LTS/wanxiang-lts-zh-hans.gram`，382,124,076 bytes，SHA-256 `9f521bdb673cd6b75d48c720955b4fdccc0dcdf746bde605b810026e54448a2f` | 数据 CC BY 4.0；附仓库 LICENSE / LICENSE-SCOPE / NOTICE，固定 `0694dcca1f0d02d3a4eede6ee39719717fc895c1` |
| Emoji | `rime/rime-emoji@39d232996de79a95d7bf4b5e8533feed5326b075` | LGPL-3.0，包内另有完整 GPL-3.0 条款 |
| 双拼 | `rime/rime-double-pinyin@01a13287cbd27819be1c34fa1ddc1b3643d5001b` | GPL-3.0 |

地址核对：`rime/librime-octagram` 返回 404，真实插件仓库为 `lotem/librime-octagram`。
`amzxyz/RIME-LMDG` 已重定向到 `amzxyz/rime-wanxiang-data`。LTS tag 的文件若被上游替换，
旧 SHA 校验会失败，绝不悄悄跟随更新。只消费万象数据，不复制其未独立授权的应用程序代码。

## 实际链路

### Octagram / 万象

- 鸿蒙依赖与插件均显式指定 `OHOS_COMPATIBLE_SDK_VERSION=23`。构建明确指定
  `RIME_PLUGINS=octagram`、merged static plugin，归档/动态库包含
  `rime_require_module_octagram`、`Octagram::Query`。移动桥显式 require/load 模块，防止
  静态链接裁剪。无外部插件加载、无网络 scorer。
- `--wanxiang` 显式按需拉取并打包 gram；不传该参数时不下载模型，并清除该打包目录里的
  旧 opt-in 模型。网络/摘要错误使显式 opt-in 构建失败，不能带错模型继续发包。
- 只有实验 actor 的 lazy `openless_pinyin_exact` schema 在模型存在时写入
  `grammar/language: wanxiang-lts-zh-hans`，由 librime Poet/BeamSearch 做整句语法评分。
  旧 learning/private schema 不加 grammar，不更换词典、不改旧 fuzzy patch。
- 上游 `OctagramComponent::Create` 默认即使没有 grammar/language 也返回对象，会让无模型
  schema 走 beam 路径。本构建在**外部源码缓存**施加小型显式补丁：没有配置或数据库无法
  Load 时返回 nullptr，沿用原词频策略；补丁与来源写入 `librime-octagram-NOTICE`。
- 双端安装器不沿用已取消打包的旧模型；已有 public-update 目录补齐模型与许可，不改其
  pinyin 表。保留 `openless-data-version.txt` 的既有 Ice 身份，避免破坏公共词典校验。

### OpenCC Emoji

- 拉取并打包原始 `emoji.json`、`emoji_word.txt`、`emoji_category.txt`，不维护另一份大表。
- 两端 `prepareNativeLexicon` 把可选映射和许可复制到 actor 使用的独立本地资产目录；
  Core 从同一 OpenCC 表读取完整词/分类条目，保留 emoji 的 ZWJ/变体选择符，不拆 grapheme。
  通过已使用的 OpenCC T2S 转换关键词，兼容上游繁体关键词与简体候选。
- 有界解析、每词最多 8 个；只在 `advanced()` 普通/已验证字段准入后查询，且 `emoji`
  默认 false。推荐追加到普通候选后，不抢首位；旧包缺少表时仍有原来的小型回退。

### 官方双拼

- 六份官方 schema 全量固定下载到资产目录；自然码、小鹤、微软的 Core 编码逐音节对照
  官方 algebra，同时新增智能 ABC (`abc`)、拼音加加 (`pyjj`)、紫光 (`ziguang`)。
- `test-ime-upstreams.py` 对官方 erase/derive/xform/xlit 运算生成**外部** oracle，验证
  408 个合法音节 × 6 个官方方案 = **2,448 项**，同时检查官方双码别名可反解。
  微软 `ou`、拼音加加零声母 `o` 系列别名由此补齐。搜狗保留原有独立零声母约定；
  官方仓库没有搜狗 schema，不伪称它有。
- 双端原生设置支持三个新增方案，紫光分号第二键走双拼而不是标点；Android 保留已有
  5/6 号五笔选项位置，新方案追加到 7/8/9，旧灰度/旧 Rime 设置不受影响。

## 可复现验证

保留外层 `CARGO_TARGET_DIR` 与 `RUSTC_WRAPPER=sccache`，不设置新的 target 目录。
大件、构建输出和日志均留在外部 cache。

```sh
python3 scripts/tests/test-ime-assets.py
python3 scripts/tests/test-ime-upstreams.py
python3 openless-all/app/scripts/build-mobile-rime.py harmony --wanxiang --jobs 4
python3 openless-all/app/scripts/build-mobile-rime.py android --ndk "$ANDROID_NDK_HOME" --wanxiang --jobs 4

OPENLESS_IME_TEST_ASSET_DIR="$OPENLESS_CACHE_ROOT/mobile-rime/data" \
  cargo test --manifest-path openless-all/app/Cargo.toml -p openless-core --locked -j 2
cargo test --manifest-path openless-all/app/Cargo.toml -p openless-harmony-host --locked -j 2
cargo build --manifest-path openless-all/app/Cargo.toml -p openless-harmony-host --locked -j 2
cargo test --manifest-path openless-all/android/rust/Cargo.toml --locked -j 2
cargo build --manifest-path openless-all/android/rust/Cargo.toml --locked -j 2

# JAVA_HOME 指向完整 JDK，JSON_JAR 为 org.json jar；本机需 librime.so.1 / libmarisa.so.1。
export IME_LIVE_JNI_LIBRARY="$CARGO_TARGET_DIR/debug/libopenless_lib.so"
export IME_HARMONY_LIVE_LIBRARY="$CARGO_TARGET_DIR/debug/libopenless_harmony_host.so"
python3 scripts/test-ime-upstreams-native.py
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
bash scripts/test-ime-speech-preedit.sh

# 标准 Robolectric 与专门的真实 JNI 用例分开执行，skip 不算通过。
(cd openless-all/android && env -u IME_LIVE_JNI_LIBRARY -u IME_HARMONY_LIVE_LIBRARY \
  ./gradlew :app:testDebugUnitTest :app:compileDebugKotlin --offline)
```

专门 native 验证使用生产 `rime_engine.cpp` / `android_jni.cpp`，只添加 test-only 生命周期/
模型 Query probe；同时测试模型存在、无模型两个独立进程/用户目录。Java 实际调用生产 Rime
JNI → 新方案解码 → Core JNI publish，检查 Emoji 和 preview 零编辑器写入；不是 mock JNI。
C ABI 场景额外覆盖显式选词/ack/Undo、私密拒绝、五笔和词典预测。

API 23 验证使用外部 SDK 项目 `compatibleSdkVersion=6.1.0(23)`、compile SDK `26.0.1`。
ArkTS 兼容构建移除该**验证副本**的 externalNativeOptions，单独验证前端；另外以 API 23
工具链真实编译生产 `openless_rime_engine`。此验证不冒充完整新鲜 Rust OHOS 发布包或真机验收。
仓库 build-profile 与三个禁改文件不变。

## 本批结果

日志：`/data-win/openless-cache/agent/scratch/ime-upstream-validation/`，不进 Git。

| 检查 | 结果 / 证据 |
| --- | --- |
| 下载、缓存、可选打包 | **8 项通过**；含下载/缓存篡改拒绝、checkout 输出拒绝、取消 opt-in 后 Android restage 不残留模型 |
| 官方双拼 | **2,448 项通过**；`official-final.log`，6 方案全部合法音节及双码别名 |
| Core 全量 | **2,352 通过、0 失败、14 ignored**；`core-final.log`，同时指定真实外部资产，新增 OpenCC 全表检查；ignored 的官方 oracle 已单独显式执行通过 |
| 鸿蒙 Rust | **9/9**；`harmony-rust.log`，新建 host cdylib 成功 |
| Android Rust | **142/142**；`android-rust.log`，新建 JNI cdylib 成功 |
| 移动 librime | **双端通过**；`build-android-final.log` / `build-harmony-final.log`，明确 `rime_plugins_modules: octagram`；Android arm64 JNI 含真实 Octagram Query 符号 |
| 鸿蒙 API 23 native | **通过**；`harmony-native.log`，API 23 工具链真实编译生产 Rime/predict bridge 静态目标 |
| 真实 Rime / C ABI / JNI | `upstreams-native-verified.log`：生产 Rime JNI → Core JNI，7 个双拼方案、扩充 Emoji、preview 零写入；C ABI 另验私密门禁、五笔86/98、ack/Undo、T9、fuzzy隔离与真实 predict.db；模型与无模型各独立进程执行 |
| 万象确实读取 | 模型 probe 对 `中华人民 + 共和国` 得 **10.3327**，`中华人民 + 咖啡` 得 **4.4447**；整句 `wojintianxiangqubeijing` 得 `我今天想去北京`；无模型 probe 返回 NaN，exact schema 不写 grammar，正常词频解码通过 |
| 原双端 live 协调器 | **通过**；`live.log`，53 个 Kotlin JNI 用例及 TS / Rust C ABI 协调器场景；`adapters.log` / `speech-preedit.log` 通过 |
| Android Gradle | **538 项：485 通过、53 JNI 专用 skip、0 失败**；`gradle-verified.log`，Kotlin 兼容编译通过；53 skip 由上述真实 JNI 独立执行补齐，不把 skip 算通过 |
| 鸿蒙 API 23 ArkTS | **通过**；`arkts-verified.log`，兼容 SDK 23 / compile SDK 26.0.1 的外部前端兼容构建；保留现有 deprecated / syscap 告警 |
| 格式 / 范围 | 修改的 Rust 文件 `rustfmt --check`、Python 编译、shell 语法、`git diff --check` 通过；iOS 与三个禁改文件均无 diff |

首轮验证问题均保留在外部日志：共享 archive 解包竞争补了跨进程锁；官方 oracle 找出并修正
零声母别名；Android 五笔位置固定、新方案追加；Gradle 首轮误继承旧 JNI 路径，最终标准
Robolectric 与新鲜 host JNI 分开执行；ArkTS 的 catch throw 改为显式 Error。SDK 验证项目
另补齐真实 web-dist 资源，未修改业务源码来绕过资源错误。真实 native runner 为每轮创建全新
Wubi 用户目录，并在空草稿时配置方案，避免复用旧测试状态。

不声称已做实体 Android/鸿蒙设备的延迟、内存、系统输入或灰度验收。模型首次加载与设备
性能仍需设备侧验证。
