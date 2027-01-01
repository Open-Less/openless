# OpenLess 重构本地 Issue 清单与大规模并行调度图

> **为什么能大规模并行？**
> 架构严格遵循**依赖倒置原则（DIP）**与**深模块抽象接缝**：`01` 一次性定义好所有领域值类型、外部抽象端口（Port Traits）和唯一应用层门面（`CoreFacade`）契约，并在根 `Cargo.toml` 预置全部独立 crate 空骨架占位。
> 一旦 `01` 审批通过，**Wave 2 中多达 9 张票（`02`～`09` + `12`）彼此完全零代码依赖、零目录重叠，可由调度 Agent 大批量并行开发**。

---

## 5 波次并行拓扑图（DAG）

```mermaid
flowchart TD
    subgraph W1["Wave 1 · 架构总闸（1 票，审完再放行）"]
        T01["01 三层蓝图、抽象端口与空仓骨架"]
    end

    subgraph W2["Wave 2 · 大规模并行开发（最多 9 票同时推进！零代码冲突）"]
        T02["02 存储、凭据与老数据迁移"]
        T03["03 供应商、多渠道与本地 ASR"]
        T04["04 听写引擎、DSP 与投递策略"]
        T05["05 风格包、词典、纠错与历史"]
        T06["06 划词语音、问答、编程与远程"]
        T07["07 E2EE 云同步重接与市场"]
        T08["08 引导、权限、设置与更新"]
        T09["09 桌面 UI Kit 与 API 底座"]
        T12["12 桌面三平台原生系统适配层"]
    end

    subgraph W3["Wave 3 · 应用层组装 + 桌面页面并行（2 票同时推进）"]
        T10["10 应用层总装与跨模块集成 TDD"]
        T11["11 桌面全部页面与胶囊 1:1 还原"]
    end

    subgraph W4["Wave 4 · 桌面组合根装配、静态资产补齐与核心验证"]
        T13["13 桌面装配、零环体检与本机验证"]
    end

    subgraph W5["Wave 5 · 全新云端 CI/Workflow、一次全绿与最终 DMG 交付"]
        T14["14 全新云端 CI、单产物 DMG 验收与冻结移动端 FFI"]
    end

    T01 --> T02
    T01 --> T03
    T01 --> T04
    T01 --> T05
    T01 --> T06
    T01 --> T07
    T01 --> T08
    T01 --> T09
    T01 --> T12

    T02 --> T10
    T03 --> T10
    T04 --> T10
    T05 --> T10
    T06 --> T10
    T07 --> T10
    T08 --> T10

    T09 --> T11

    T10 --> T13
    T11 --> T13
    T12 --> T13

    T13 --> T14
```

---

## 并行波次与依赖总表（共 14 张本地 Issue）

| 波次 | 并行度 | 编号 | 文件名 | 独立 Crate 范围 | Blocked by |
|---|---|---|---|---|---|
| Wave 1 | 1（总闸） | 01 | `01-architecture-blueprint-and-workspace-skeleton.md` | 全局契约与根工作区 | 无 |
| Wave 2 | **9 路并行** | 02 | `02-storage-credentials-and-legacy-migration.md` | `adapters/storage` + `adapters/credentials` | 01 |
| Wave 2 | **9 路并行** | 03 | `03-provider-registry-channels-and-local-asr.md` | `domain/providers` + `adapters/providers` | 01 |
| Wave 2 | **9 路并行** | 04 | `04-dictation-engine-audio-dsp-and-text-delivery.md` | `domain/dictation` | 01 |
| Wave 2 | **9 路并行** | 05 | `05-styles-vocabulary-correction-and-history.md` | `domain/knowledge` + `domain/history` | 01 |
| Wave 2 | **9 路并行** | 06 | `06-selection-voice-qa-coding-agent-and-remote.md` | `domain/assist` + `domain/remote` | 01 |
| Wave 2 | **9 路并行** | 07 | `07-cloud-sync-and-marketplace-integration.md` | `adapters/sync` + `adapters/marketplace` | 01 |
| Wave 2 | **9 路并行** | 08 | `08-onboarding-permissions-settings-and-updates.md` | `domain/lifecycle` | 01 |
| Wave 2 | **9 路并行** | 09 | `09-desktop-ui-kit-and-core-api-client.md` | `adapters/desktop-ui-kit` | 01 |
| Wave 2 | **9 路并行** | 12 | `12-desktop-os-adapters-macos-windows-linux.md` | `adapters/os-{macos,windows,linux}` | 01 |
| Wave 3 | **2 路并行** | 10 | `10-application-composition-and-integration-tdd.md` | `crates/application` | 02, 03, 04, 05, 06, 07, 08 |
| Wave 3 | **2 路并行** | 11 | `11-desktop-views-1to1-parity.md` | `adapters/desktop-views` | 09 |
| Wave 4 | 1（代码验收） | 13 | `13-desktop-assembly-assets-and-local-verification.md` | `apps/desktop` + `shared/` | 10, 11, 12 |
| Wave 5 | 1（CI 与交付） | 14 | `14-cloud-ci-workflow-and-final-dmg-release.md` | `.github/workflows/` + FFI 契约 | 13 |
