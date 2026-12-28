# 独立质量复核记录 · B0 基线冻结

> 复核日期：2026-12-24（北京时间）
> 复核人：05 独立质量与安全
> 复核对象：仓库 `hoozhongyuan-stack/hope_rust_traeteam_1220`，分支 `b0/baseline`，提交 `e048df5239277ae5e53acd28bf9ce7f0d4473c4c`，草稿 PR [#1](https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/pull/1)（未合并 `main`）
> 比对源：`/home/trae/knowledge/官网1223/`（13 份 V1.0 正式文档）
> 复核方式：只读复核（临时只读克隆 `/tmp/b0-review`）；仅新增本文件并单独提交，不修改被测实现与其他文档
> 环境：Linux；Python 3.13；git 2.56.1（本地）；GitHub CLI 已登录；未运行 Docker/Rust/Node（B0 无业务代码）

## 1 结论

**不通过（暂不放行 B0 验收）。** 8 项复核中 6 项通过、2 项失败：

- 失败项 4：追踪矩阵总数（117 / 201 / 1373 / 313）与原文一致，但 3 行引用了模块中不存在的 API 分组「建档配置」。
- 失败项 5：契约测试清单 20 条断言与报告 16+4 一一对应，但 `CT-B04` 的期望首响到期时间计算错误（07-10 09:20 应为 07-10 09:10）。

两项均为文档事实性错误，可稳定复现，阻断 B0 转「已验收」；未发现业务代码、分支越界、归档原文篡改或 CI 失败隐瞒。

## 2 逐项复核结果

| # | 复核项 | 结果 | 关键证据 | 说明 |
|---|---|---|---|---|
| 1 | 13 份归档与源文件逐字节一致，SHA256SUMS 可校验 | 通过 | `cmp` 13/13 OK；`sha256sum -c SHA256SUMS.txt` 13/13 OK；`check_docs.py` 通过 | 归档路径、文件名、内容均一致 |
| 2 | PROJECT.md 范围、16 模块、B0–B6 计划与已批准计划一致 | 通过（有范围限制） | 16 模块名称与来源章节对照 SRS §0.2 及 01–04 目录一致；范围外/技术基线对照 SRS §0.1、技术栈 §1.3/§3.3、总体架构 §2.2 一致；B1–B6 覆盖全部 16 模块 | 环境中无独立「已批准计划」原件，仅按团队规则与正式文档核对，未做原件逐字比对 |
| 3 | PROGRESS.md 六列齐全、无预填完成、时间为北京时间、B0 与实际相符 | 通过（附建议） | 表头含 `批次/任务/负责人/状态/证据/北京时间更新时间`；B0 共 8 行均为「进行中」，B1–B6 共 7 行均为「未开始」；无「已验收」预填；时间 `2026-12-24 14:46` 与提交 `+0800 14:47:07` 相符 | 按台账自身定义，实施完成待复核可标「待验收」；建议整改后由 03 更新为「待验收」 |
| 4 | 追踪矩阵 117 需求 / 201 页面 / 1373 接口 / 313 表可复现，待补如实 | **失败** | 总数与分模块数全部复现；117 行章节号/标题全量匹配；201 页标题与 313 表表名全量匹配；14 行含「待补」，无失效编号引用；**但 3 行引用不存在的 API 分组「建档配置」** | 见阻断项 B0-QA-02；未发现用「待补」掩盖计数缺口 |
| 5 | 契约清单 20 条与 16+4 一一对应，不编造，反推有标注 | **失败** | 覆盖对照表 16 行 + 4 边界与报告 §2 的 16 行、§1.1–1.4 一致；20 条均含场景/输入/预期/失败条件；CT-10 反推参数已标注；**但 CT-B04 期望时间算术错误** | 见阻断项 B0-QA-01；其余 19 条抽查来源一致 |
| 6 | AGENTS.md 硬规则与团队工程基线一致 | 通过 | 旧商城/防超卖不适用（§1）、金额定点禁浮点（§3）、写操作幂等（§4）、逐对象鉴权与站点/主体/客户隔离（§5）、日志脱敏（§6）、迁移与运行账号分离（§7）均可定位；覆盖率 80% 与《技术栈方案》§7.1 一致 | 未发现与团队基线冲突项 |
| 7 | CI 工作流与最近两次运行一致，跳过符合设计，无忽略失败 | 通过 | 两次运行 `51529785069`（push）与 `51529919879`（pull_request）结论均为 `success`；`文档与基线检查`、`探测业务目录` 通过；探测日志 `Cargo.toml: false; Node workspace: false`；Rust/Node 因 `if` 条件跳过 | 无失败/取消/被忽略失败；仅有 Node 20 弃用告警，不影响结果 |
| 8 | 未合并 main、未打 tag、无业务代码越界 | 通过 | `origin/main=d8f85aa`、`b0/baseline=e048df5`，`main` 为基线祖先；PR #1 为 OPEN draft、`mergedAt=null`；`git ls-remote --tags` 为空；`git diff --name-only origin/main..HEAD` 共 21 个文件全为文档/CI 骨架 | 无 `Cargo.toml`、`package.json`、业务源码或基础设施文件 |

## 3 阻断项与影响

### B0-QA-01（中）契约断言 CT-B04 首响到期时间计算错误

- **位置**：`docs/contracts/跨模块衔接规则-契约测试清单.md:380`（输入）、`:384`（预期）。
- **输入**：合同服务日历 09:00–18:00、周末休息、无暂停；P2 工单 T1 首响 30 分钟，提交时间 `2026-07-09 17:40`（周四）。
- **文档预期**：`07-10 09:20 首响到期`。
- **复算**：07-09 17:40–18:00 消耗 20 服务分钟，剩余 10 分钟；07-10 09:00 起算 10 分钟，到期应为 **07-10 09:10**。09:20 对应的是 17:50 提交（与 CT-10 示例相同），疑似复制未改数。
- **复现命令**：
  ```bash
  python3 - <<'PY'
  import datetime
  submit = datetime.datetime(2026, 7, 9, 17, 40)
  used = (datetime.datetime(2026, 7, 9, 18, 0) - submit).total_seconds() / 60
  remain = 30 - used
  print(used, remain, (datetime.datetime(2026, 7, 10, 9, 0) + datetime.timedelta(minutes=remain)).time())
  PY
  # 实测输出：20.0 10.0 09:10:00
  ```
- **依据**：`docs/requirements/02-合同项目工单与财务对账-正式需求-V1.0.md` §3.4（P2 首次有效响应 30 分钟，仅累计服务日历内时间）。
- **影响**：该断言如按文档实现为测试，将把正确实现判为失败；测试预期与输入及正式需求矛盾。
- **建议修复**：将预期改为 `07-10 09:10`（或将提交时间改为 `17:50` 并同步调整输入）；修复后重新运行文档检查并复验。

### B0-QA-02（中）追踪矩阵 3 行引用不存在的 API 分组「建档配置」

- **位置**：`docs/traceability/需求追踪矩阵.md:100`（REQ-03-1.2）、`:198`（REQ-09-3.1）、`:309`（REQ-16-6.2）。
- **现象**：上述 3 行的「API 分组」列均含「建档配置」，但原文对应模块无此分组：
  - 模块 03 合同管理（API 文档第 13118 行起）：业务操作 / 资料维护 / 人工流转 / 记录列表 / 记录详情，共 5 组；
  - 模块 09 组织架构与权限（第 35717 行起）：业务操作 / 资料维护 / 人工流转 / 记录列表 / 记录详情，共 5 组；
  - 模块 16 商业授权与私有化部署管理（第 60155 行起）：业务操作 / 人工流转 / 记录列表 / 记录详情，共 4 组。
- **复现命令**：
  ```bash
  grep -n 'REQ-03-1.2\|REQ-09-3.1\|REQ-16-6.2' docs/traceability/需求追踪矩阵.md
  grep -nE '^## (03|09|16) |^### (业务操作|建档配置|资料维护|人工流转|记录列表|记录详情)　' \
    docs/requirements/API接口详细设计-V1.0.md
  # 模块 03/09/16 的分组标题中均无「建档配置」
  ```
- **影响**：矩阵声称这些需求条目映射到不存在的 API 分组，追踪关系失真，B1 设计评审/测试拆分会追查不存在的分组；与矩阵「只填写能由原文直接定位的内容，不编造」的声明不符。
- **建议修复**：将 3 行中的「建档配置」删除或改为「待补（原文档无建档配置分组）」，保持模块总览计数不变；修复后复验。

## 4 通过项证据摘要

### 4.1 归档一致性（项 1）

```text
$ cd /tmp/b0-review/docs/requirements && sha256sum -c SHA256SUMS.txt
01-官网管理与CRM客户管理-正式需求-V1.0.md: OK
...（13 份全部 OK，无 FAILED）

$ for f in docs/requirements/*.md; do b=$(basename "$f"); cmp -s "$f" "/home/trae/knowledge/官网1223/$b" && echo "OK $b" || echo "DIFF $b"; done
13 行均为 OK

$ python3 scripts/ci/check_docs.py
文档基线检查通过：13 份需求归档校验和一致；治理文档齐全；进度表/追踪矩阵/契约清单结构完整；本地链接有效。
```

### 4.2 追踪矩阵计数复现（项 4 的通过部分）

- 需求条目：`117` 行 `REQ-` 数据行，等于 16 模块正式需求三级小节总数（13+18+5+6+7+7+7+7+6+7+5+6+4+5+7+7=117），117 行章节号与标题逐条匹配原文。
- 页面：`grep -oE 'UI-[0-9]{2}-[0-9]{2}' docs/requirements/系统页面及交互详细设计-V1.0.md | sort -u | wc -l` → `201`；分模块 27/13/7/11/12/11/10/8/17/8/9/9/11/15/23/10，全部与矩阵总览一致；页面标题清单与原文一致。
- API：`grep -oE 'API-[0-9]{2}-[0-9]{3}' docs/requirements/API接口详细设计-V1.0.md | sort -u | wc -l` → `1373`；16 模块 API 数及分组数、各分组项数均与原文标题一致。
- 数据表：`grep -cE '^### [0-9]{2}\.[0-9]{2} ' docs/requirements/数据库详细设计-V1.0.md` → `313`；分模块 25/31/12/18/19/25/20/17/19/14/16/19/13/11/35/19，全部与矩阵一致；矩阵表号、表名与原文一致。
- 「待补」：共 14 处（API 12 行、表 6 行、页面 6 行，存在同行多处），集中在模块入口总览、跨模块报表/智能体、验收场景；所有已填 UI/表编号均存在于原文；总数未被「待补」掩盖。

### 4.3 契约清单对应关系（项 5 的通过部分）

- 覆盖对照表：CT-01～CT-16 对应报告 §2 的 16 行；CT-B01～CT-B04 对应报告 §1.1–§1.4；模块编号与报告「涉及业务」一致。
- 20 条均包含场景、输入、预期、失败条件字段（CT-11 按场景 A/B 分列）。
- 引用表号 55 处（含 `表 xx.yy`）均在数据库设计中存在，无失效表号。
- 反推标注：CT-10 输入 2 已明确标注「测试夹具按报告案例 5 的到期时点反推…正式需求或合同另有约定时以原文为准」；复算 17:50 提交、30/480 服务分钟、09:00–18:00 日历，周一 09:20 首响、16:50 解决正确。

### 4.4 工程规则与 CI（项 6、7）

- AGENTS.md 关键条款位置：旧商城与防超卖不适用 `§1`（第 8 行）；提交前检查 `§2`；金额定点/禁浮点 `§3`（第 42–44 行）；写操作幂等与并发一致性 `§4`（第 50–54 行）；逐对象鉴权与站点/主体/客户隔离 `§5`（第 58–63 行）；日志脱敏与审计 `§6`（第 67–70 行）；迁移与运行账号分离 `§7`（第 75–77 行）。
- CI 工作流：[.github/workflows/ci.yml](https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/blob/b0/baseline/.github/workflows/ci.yml)（102 行，head `e048df5`）。
  - Run [51529785069](https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/actions/runs/51529785069)（`push`，`b0/baseline`）：`文档与基线检查` success，`探测业务目录` success，`Rust…` skipped，`Node…` skipped，整体 `success`。
  - Run [51529919879](https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/actions/runs/51529919879)（`pull_request`，PR #1）：同上，整体 `success`。
  - 探测作业日志两次均为 `Cargo.toml: false; Node workspace: false`，与 `ci.yml` 中 `rust`/`node` 的 `if` 条件（`needs.detect.outputs.rust/node == 'true'`）一致；仓库无 `Cargo.toml`、`package.json`、`pnpm-workspace.yaml`。
  - 文档作业日志：`文档基线检查通过：13 份需求归档校验和一致；治理文档齐全；进度表/追踪矩阵/契约清单结构完整；本地链接有效。`

### 4.5 分支状态（项 8）

```text
$ git merge-base --is-ancestor origin/main HEAD && echo ok
ok   # origin/main=d8f85aa325d5994daf82c9f2ca3b8ab6e5251560，HEAD=e048df5239277ae5e53acd28bf9ce7f0d4473c4c

$ git ls-remote --tags origin
（无输出）

$ git diff --name-only origin/main..HEAD | wc -l
21   # .github/workflows/ci.yml、AGENTS.md、docs/**、scripts/ci/check_docs.py；无业务代码

$ gh pr view 1 --repo hoozhongyuan-stack/hope_rust_traeteam_1220 --json state,isDraft,mergedAt,baseRefName,headRefName
{"baseRefName":"main","headRefName":"b0/baseline","isDraft":true,"mergedAt":null,"state":"OPEN"}
```

## 5 未测项与限制

1. 环境中无独立存放的「已批准 B0–B6 计划」原件；项 2 仅对照团队规则说明、SRS 与 01–04 正式文档核对模块、范围与批次覆盖，未做原件逐字比对。
2. B0 无业务代码：未执行 Rust/Node 构建测试、集成/契约测试、性能压测、离线安装、备份恢复演练；CI 中 Rust/Node 按设计跳过，不视为缺测。
3. 追踪矩阵 117 行业务语义与分组归属做了全量结构/编号/标题/存在性校验及每模块抽样，未逐行人工复核全部跨模块语义（B0 骨架已声明 B1 细化）。
4. 未核查 GitHub 分支保护规则、必需审批人等仓库设置，仅核对 PR 与 refs 实际状态。
5. 本次未修改任何实现代码、归档原文或被测文档；仅新增本复核记录。

## 6 B0 状态建议

**建议维持「进行中」（整改中），暂不转「待验收/已验收」。**

- 理由：B0 交付物中有 2 处可复现的文档事实错误（CT-B04 时限计算、3 行不存在的 API 分组引用），独立复核未通过；按验收规则「证据不足/未通过不放行」。
- 后续：由 03 仅修正上述 2 处文档，重跑 `python3 scripts/ci/check_docs.py` 与 `sha256sum -c` 并推送；05 复验两项后，可将 B0 更新为「待验收」并由助理转负责人确认，或按流程转「已验收」。两项修复不涉及业务代码与基础设施，风险低。

---

## 7 复验记录（2026-12-24 第二次复核）

> 复验对象：`b0/baseline` 提交 `ac002ae2635f9bad959e56ec4b15ebff38b168e7`（父提交 `ab64b87`），已推送至远端；PR [#1](https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/pull/1) 头提交为 `ac002ae`。
> 复验触发：03 反馈已按复核意见整改（仅改 2 个文件 4 行）。
> 复验人：05 独立质量与安全；复验日期：2026-12-24（北京时间）。

### 7.1 整改范围核对

`git show --stat ac002ae` 与 `git diff ab64b87..ac002ae -- docs/contracts docs/traceability` 实测：

- 变更文件 2 个、4 行新增/4 行删除，无其他文件改动：
  - `docs/contracts/跨模块衔接规则-契约测试清单.md`：`CT-B04` 预期第 1 条修正。
  - `docs/traceability/需求追踪矩阵.md`：`REQ-03-1.2`、`REQ-09-3.1`、`REQ-16-6.2` 的 API 分组修正。
- 归档原文、PROJECT、PROGRESS、AGENTS、CI 工作流、`check_docs.py` 与本复核记录均未改动。

### 7.2 两项阻断项复验

| 编号 | 复验结果 | 证据 |
|---|---|---|
| B0-QA-01（CT-B04 时限） | **已关闭** | `docs/contracts/跨模块衔接规则-契约测试清单.md:384` 已改为「07-09 17:40–18:00 用 20 分钟，余 10 分钟，07-10 09:10 首响到期」；复算 17:40→18:00 为 20 服务分钟，30−20=10 分钟，07-10 09:00 起算到期 09:10，与输入、02 正式需求 §3.4 一致。同条 W1：07-08 15:00 激活、1 个工作日（09:00–18:00）到期 07-09 15:00，复算一致；其余时间点（07-08 周三、07-14 恢复）无误 |
| B0-QA-02（追踪矩阵 API 分组） | **已关闭** | `docs/traceability/需求追踪矩阵.md:100/198/309` 三行已删除不存在的「建档配置」；对照 API 原文：模块 03、09 为 5 组，模块 16 为 4 组，均与修正后引用一致；全量脚本复验 `ERRORS: 0`（API 分组、UI 编号、表号、总览计数、117 行标题/章节、页面与表清单均无错误引用） |

### 7.3 回归检查（其余六项与整体）

| 项 | 回归结果 | 证据 |
|---|---|---|
| 1 归档一致 | 通过 | `python3 scripts/ci/check_docs.py` 通过；`sha256sum -c SHA256SUMS.txt` 13/13 OK；`cmp` 对源 13 份无 DIFF |
| 2 PROJECT | 通过（保留原限制） | 文件未改动；范围/16 模块/B0–B6 覆盖关系无变化；仍无外部批准计划原件可逐字比对 |
| 3 PROGRESS | 通过 | 文件未改动；六列齐全、无预填完成、时间为北京时间；整改后建议由 03 将 B0 更新为「待验收」 |
| 4 追踪矩阵 | 通过 | 总数仍为 117 / 201 / 1373 / 313；117 行章节/标题、各模块页面/API 分组/表数/表名全部匹配原文；3 处无效分组引用已清除，脚本全量检查 0 错误 |
| 5 契约清单 | 通过 | 20 条（CT-01～CT-16 + CT-B01～CT-B04）对应关系未变；55 处表号引用 0 缺失；CT-B04 时间已修正；CT-10 反推标注仍在；无新增错误 |
| 6 AGENTS | 通过 | 文件未改动；硬规则与工程基线一致 |
| 7 CI | 通过 | 整改提交触发 run [51534888634](https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/actions/runs/51534888634)（push）与 [51534895245](https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/actions/runs/51534895245)（pull_request），均为 `success`；文档/探测作业 success，探测日志 `Cargo.toml: false; Node workspace: false`，Rust/Node 按设计 skipped，无被忽略失败 |
| 8 分支状态 | 通过 | `origin/main=d8f85aa` 未变，`main` 仍为 `ac002ae` 祖先；`git ls-remote --tags` 为空；PR #1 仍 OPEN draft、`mergedAt=null`；`origin/main..ac002ae` 共 22 个文件，全部为文档/CI/复核记录，无业务代码；`ac002ae` 仅改 2 个文档 |

### 7.4 复验结论与 B0 状态

- **复验通过：两项阻断项 B0-QA-01、B0-QA-02 均已正确关闭，未发现新引入错误；原 8 项复核全部满足（项 2 保留「无外部批准计划原件」的核对范围限制）。**
- **B0 可以转「待验收」**：整改提交仅修正两处文档事实错误，`check_docs.py`、SHA256SUMS 校验与 CI 均通过，独立复核证据已留存于本文件。
- 按《进度台账》状态口径，独立验收通过并留存证据后也可具备转「已验收」条件；建议先由 03 更新 `docs/PROGRESS.md` 状态为「待验收」，由助理/负责人确认后转「已验收」（05 不自行修改台账）。

---

## 8 B1 平台底座（后端与契约）独立验收记录

> 验收日期：2026-12-24（北京时间）
> 验收人：05 独立质量与安全
> 验收对象：仓库 `hoozhongyuan-stack/hope_rust_traeteam_1220`，分支 `b1/platform`，实现提交 `3482bea`、台账提交 `3f441ed`（`origin/main=d8f85aa`，未合并 `main`、无 tag）
> 依据：`docs/requirements/` 13 份 V1.0 文档（重点 03 正式需求 §3、04 正式需求 §5、专项操作权限与状态机矩阵 G05/G06/G08/G18/G19/G28、API 接口详细设计公共契约与模块 09/15、数据库详细设计 09.01–09.19、15.01–15.27、15.33、01.01）与 `AGENTS.md`
> 方式：只读审查代码与迁移；核对 GitHub Actions 运行与日志；本地执行文档/基线/分支校验。未修改任何实现代码或被测文档，仅追加本记录并单独提交。
> 环境：Linux；Python 3.13；git 2.56.1；GitHub CLI 已登录；本地无 PostgreSQL/Docker/`cc`，且默认 `cargo` 因 rustup 镜像缺少 `1.100.1` 元数据无法启动（CI 使用 `RUSTUP_TOOLCHAIN=stable`，实际为 rustc 1.100.1）。因此 23 项测试的实测证据来自 CI 真实 PostgreSQL 18 运行日志，本地仅复核静态代码、文档与分支。

### 8.1 结论

**不通过（暂不放行 B1 验收，建议维持「待验收」并转整改）。** 7 项复核中：1 项通过、5 项失败、1 项部分通过/未测；核心风险为：

1. **账号激活/密码重置链路不可完成**：生成挑战时丢弃原始凭据，接口只返回 `challenge_id`/`expires_at`，而完成接口必须提交原始 `token`；B1 无任何渠道可取得该凭据，且字段名与契约（`proof`）不一致。
2. **MFA 未强制执行**：`mfa_required=true` 的账号登录时仍签发并写入有效会话，后续鉴权不校验 MFA，返回 `authenticated=false` 但令牌可用。
3. **角色授权未绑定任职有效性**：加载规则只校验绑定时间窗/角色启用，未校验 `assignment_id` 对应任职是否仍在有效期，调岗/任职结束后权限仍生效。
4. **跨站点/跨客户隔离与最小权限存在缺口**：员工 `GET /portal/contexts` 无鉴权且返回全部站点；`sys_audit` 列表无站点/主体/客户过滤，绑定站点会话仍可读其他站点审计；内置 `org_admin` 以 `resource='*'` 全量授权，覆盖 `iam_member`、`sys_audit` 等超出其默认范围。
5. **审批/授权复核可绕过**：重大参数变更仅检查 `approval_id` 非空，不校验审批单、复核人或提交人；`create_binding` 未校验敏感授权复核与“不超出可授范围”；`create_rule` 未做范围/字段越权校验。
6. **响应泄露联系方式明文**：`get_record`/`list_records`/幂等重放返回原始行，`org_employee.phone/email` 未脱敏，字段权限 `field_modes` 未执行；与 `TECH.md` §10“响应视图不含联系方式明文”的声明不符。
7. **多项公共契约未落地**：CSRF 校验、响应 `ETag`、部分写接口 `Idempotency-Key`/`If-Match`、错误码、请求/响应字段（`proof`、`member_id`、`completed`、`revoked` 等）与 API 详细设计不一致；状态机幂等键未包含动作编码。
8. **边界与状态机声明有夸大**：`TECH.md` 声称 SM0909-1-A07 已实现但无代码/路由；权限目录与追踪矩阵把 API-09-035/050/051/072 等列为已落地但无对应接口；`API-09-088` 实现为员工改实名而非客户改 `extra.display_name`；`API-09-012` 已完成声明与实际不可用矛盾；`SM1505-1-A03` 在存在旧生效版本时跳过而非结束旧版切换。

### 8.2 逐项结果表

| # | 验收项 | 结果 | 关键证据与说明 |
|---|---|---|---|
| 1 | 权限与隔离（逐对象鉴权、站点/主体/客户隔离、显式禁止优先、操作权与范围不跨角色拼接、最后管理员、状态机抽查） | **失败** | 通过部分：`crates/core/src/authz.rs:338-400` 实现显式禁止优先且同规则成组判定；`authz::tests` 5 项覆盖；`disable_account`/`transition_role` 顺序场景最后管理员保护有效（`org.rs:1541-1580`、`1789-1808`）；SM0901/0903/0907/0908/0916/1501/1510/0101 边与矩阵基本一致。失败部分：① `crates/iam/src/auth.rs:476-511` 加载规则未关联 `org_assignment` 有效期/员工状态，任职结束仍授权；② `auth.rs:327-376` 与 `585-610` MFA 未强制，`mfa_required` 账号仍获得可用会话；③ `crates/iam/src/service.rs:910-974` 员工 `contexts` 返回全部未回收站点，`apps/api/src/handlers/iam.rs:1182-1193` 无鉴权；④ `records.rs:59-79` + `audit.rs:182-212` 审计列表无站点/主体/客户过滤，`load_target("sys_audit")` 仅取 `account_id`（`service.rs:473-482`）；⑤ `migrations/20261224000100_b1_platform.sql:542-549` 内置 `org_admin` 对全部资源 `*` 放行（含 `iam_member`、`sys_audit`），且空 `scope_spec` 未限制站点/主体/客户，超出 03 正式需求 §3.3 角色默认范围；⑥ `org.rs:1848-1967`/`1969-2100` 未实现 09_020_GRANT_EXCESS、敏感授权复核、09_021_RULE_SCOPE/FIELD_EXCESS；⑦ `org.rs:964-997` SM0905-1-A04/A05 未结束任职、未清会话/停权；⑧ `settings/service.rs:1035-1055` Worker 遇同键旧生效版本直接跳过而非按 SM1505-1-A03 结束旧版切换；⑨ `state.rs:72` A07 重开边无任何服务/路由实现；⑩ `login` 锁定未失效既有会话（仅靠 locked 状态拦截，解锁后旧会话恢复可用，矩阵要求失效会话）。 |
| 2 | 审计（同事务、操作人/对象/前后摘要/北京时间、只追加） | **失败** | 通过部分：大多数写服务在业务事务内调用 `audit::write_tx`（`service.rs:61-76`、`settings/service.rs:63-86`）；审计时间以 UTC `timestamptz` 存储，视图输出北京时间 `+08:00`（`crates/db/src/audit.rs:159-179`）；`sys_audit` 触发器阻止 `UPDATE/DELETE`（迁移 `516-525`），集成测试实测运行账号改写/删除失败（`b1_integration.rs:689-704`）；审计含操作人 `account_id`/`actor_ref`、对象、`changes.before/after`。失败部分：① 登录会话写入与审计不在同一事务（`auth.rs:318-365` 会话 `INSERT` 与审计 `write_direct` 分离）；② 未知账号登录审计以 `result=allow` 写入（`auth.rs:143-159`），不是拒绝；③ 仅鉴权拒绝与切换空间拒绝留痕，状态机/前置条件拒绝（409/422/428）均未写拒绝审计，与 `TECH.md:91` 声明不符；④ 变更摘要不完整：`update_site` 审计仅 name/company，遗漏 contacts/seo（`service.rs:788-797`）；`update_employee` 遗漏 phone/email（`org.rs:736-745`）；`set_calendar_exception` 更新时 before 仅 is_workday（`settings/service.rs:772`）；⑤ `preview_setting` 把配置原值写入审计与 `sys_setting`（`settings/service.rs:335-350`），敏感参数（如 `finance.bank_account`）未脱敏/凭据化；⑥ 触发器仅覆盖行级 `UPDATE/DELETE`，未覆盖 `TRUNCATE`（依赖运行账号无 TRUNCATE 授权兜底）；⑦ 登录/拒绝等敏感事件未记录请求来源 IP 等（非 B1 阻断，但审计要素不完整）。 |
| 3 | 幂等与错误码（Idempotency-Key 重放/冲突、统一响应与错误码契约） | **失败** | 通过部分：`sys_request` 唯一约束 `(principal_key, action, request_key)`，同键同内容重放、不同内容 409 `KEY_CONFLICT`（`crates/db/src/idempotency.rs:34-100`）；幂等凭据与业务写入同事务；统一成功/失败信封与 `X-Request-ID` 回写（`response.rs`、`middleware.rs`）；`If-Match` 缺失 428、过期 412 在多数修改/流转接口有效（测试 `b1_integration.rs:734-745`）。失败部分：① 写接口幂等未全覆盖：`POST /portal/context`、`POST /auth/logout`、`POST /staff/access-checks` 不要求/不记录 `Idempotency-Key`（`handlers/iam.rs:1195-1208`、`handlers/auth.rs:89-106`）；② 状态机流转幂等 `action` 未区分动作码，`org_dept/org_position/org_employee/org_handover/iam_role/cms_site` 的 `start_write` action 固定且 payload 不含路径动作，同一键+同 reason 不同动作会被当作重放（`handlers/iam.rs:254-288`、`291-333`、`527-569`、`633-675`、`956-991`；`handlers/sites.rs:155-195`）；③ 重放返回当前原始行而非原响应结构，且未按对象当前权限重新判定（仅操作权限在 `start_write` 前重验），`TECH.md:186` 已自认偏离“返回原结果”；④ 无 `ETag` 响应头（全仓库检索 `ETag` 无实现），与公共契约“单对象成功响应含 ETag”不符；⑤ 无 `X-CSRF-Token` 校验，Cookie 未加 `Secure`（全仓库仅登录返回 `csrf_token`，无校验点）；⑥ 契约字段/错误码偏差：`CompletePassword` 用 `token` 而非 `proof`（`models.rs:123-127`）；`ContextSwitch` 用 `customer_id+site_id` 而非 `member_id`（`models.rs:205-209`，API-09-018）；`logout` 返回 `logged_out` 而非 `revoked`；`complete_password` 返回 `account_id/state/sessions_revoked` 而非 `completed`；`reset_account` 缺 `reason` 与 `If-Match`；`create_account` 缺 `If-Match`；`revoke_session` 缺 `If-Match`/`reason` 且返回 `revoked` 而非 `revoked_at`；`API-15-128` 返回 412/422 `INVALID_FIELD` 而非 409 `15_128_PROFILE_CHANGED`/422 `15_128_ENTITY_INVALID`；`API-15-129` 缺 409 `15_129_CALENDAR_LOCKED`/422 `15_129_SHIFT_INVALID`；`API-09-085` 错误码 `09_085_STATE`/`INVALID_FIELD` 而非 `09_085_POSITION_DISABLED`/`09_085_ROLE_INVALID`；`API-09-018` 拒绝返回 403 而非 409 `09_018_CONTEXT_DENIED`；`API-09-012` 错误码不符；⑦ `complete_password` 校验失败时错误导致事务回滚，`attempts+1` 丢失（`org.rs:1418-1426` + `handlers/auth.rs:172-174`），5 次上限形同虚设；⑧ `create_account`/`issue_reset_challenge` 丢弃原始凭据（`org.rs:1308`、`1368`），`complete_password` 需原始 `token`，链路不可用；⑨ `API-09-013/086` 管理员跨账号操作权限点误用 `iam_account:revoke/list`（`handlers/iam.rs:1071`、`1134`），与权限目录 `session:revoke/list`（`permissions.rs:82-93`、`364-370`）不一致。 |
| 4 | 迁移与账号分离（可执行、可回滚说明、运行账号无 DDL、校验可复现） | **通过（有保留）** | CI 证据：`postgres:18` 容器真实启动并健康检查（run 51543451447/51543892830 日志 `docker pull postgres:18`、`docker create ... postgres:18`）；迁移账号执行 `hope-migrate migrate` 连续两次输出 `migrations applied`（幂等）；`check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false` 与 `account separation ok`；`it_15_03_migration_account_separation` 断言两账号不同、运行账号 `has_schema_privilege(...,'CREATE')=false`、迁移账号为 true，且运行账号 `CREATE TABLE` 失败（`b1_integration.rs:1620-1639`）。迁移为纯新增结构，`TECH.md` §3 给出恢复点/逆序补偿迁移回退说明与运行账号授权 SQL；API/Worker 配置不读取 `MIGRATE_DATABASE_URL`（`core/config.rs:17-33`）。保留：回退仅为文档方案，未演练、无 down 迁移脚本；`check-separation` 仅校验 schema `CREATE` 权限（`crates/db/src/migrate.rs:16-21`、`apps/migrate/src/main.rs:98-107`），未校验表属主/ALTER/TRUNCATE 等 DDL 面；本地无 PostgreSQL/Docker，未能独立复跑迁移与 23 项测试。 |
| 5 | 测试真实性（23 项真跑、覆盖越权/审计/状态机前置/Worker/迁移分离、跳过或空断言） | **失败（真实性通过，覆盖不足）** | 真实性：CI 日志实测 `7 passed`（集成 `b1_integration.rs`，6.69s，列出 7 个 `it_*` 名称）、`13 passed`（hope-core）、`2 passed`（hope-iam）、`1 passed`（hope-settings），合计 23，`0 failed / 0 ignored`；两轮运行均为真实 PostgreSQL 18；未发现 `#[ignore]` 或完全空断言。覆盖/质量失败：① 无测试覆盖账号开通→激活→重置完整链路（`complete_password` 从未被调用）、MFA、CSRF、ETag、重放权限/动作冲突、跨站点审计列表、员工 `contexts`、审批绕过、绑定任职到期、最后管理员并发、日历班次重叠、Worker 到期 A04/A05、角色恢复、交接单/明细流转、字典启用、站点停用/回收等；② 弱断言：`it_15_02` 对初始化档案保存使用 `assert!(status == 200 || status == 412)`（`b1_integration.rs:1592`），并依赖共享单例 `sys_profile` 与串行锁/测试顺序；`it_15_03` 末尾 `let _ = StatusCode::OK;` 无意义（`:1640`）；③ 静默跳过：`setup()` 在未设 `DATABASE_URL` 时返回 `None`，7 项测试直接 `return` 仍记为 `ok`（`:40-44`）；`it_15_03` 缺任一环境变量直接返回 `ok`（`:1623-1628`），CI 若漏配数据库仍可能显示全绿；④ 跨主体/跨站点/跨客户隔离多为 `access_check` 或规则限定验证，未通过真实列表/详情接口覆盖会话站点跨站、跨客户成员、跨主体列表；⑤ 单元 `authz::tests` 使用 `Utc::now()` 而非固定时钟（`authz.rs:461/497` 等），虽当前规则 2020 年起无结束时间、结果稳定，但不符合 AGENTS §2 固定时钟约定。 |
| 6 | CI 证据（51543451447、51543892830 与提交一致、PostgreSQL 18 真实启动） | **通过** | `gh run view 51543451447`：`event=push`、`headBranch=b1/platform`、`headSha=3482bead8672e35b09f5aa652838df0a59a53e1a`、`conclusion=success`；`gh run view 51543892830`：`event=push`、`headBranch=b1/platform`、`headSha=3f441edf5b09e19ce04f042d161f66eeb81443ec`、`conclusion=success`。`3f441ed` 仅改 `docs/PROGRESS.md` 4 行（2 行替换），代码与 `3482bea` 一致。两轮 Rust 作业步骤均为 success：创建 `hope_migrator`/`hope_runtime` 角色、迁移两次、账号分离、fmt、clippy、build、测试；日志含 `postgres:18` 镜像拉取/容器创建、`5432` 端口映射、`migrations applied`×2、`account separation ok`、23 项测试通过。文档作业 `sha256sum -c` 与 `check_docs.py` 通过；Node 作业因无 Node 工作区按设计 skipped；无失败/取消/忽略失败。 |
| 7 | 边界声明核对（模块 9/15 已落地/未落地与代码一致性） | **失败** | 不一致项：① `TECH.md:125` 声称 SM0909-1-A07“重开（待激活）”已实现，但 `state.rs:72` 仅有边定义，无任何服务/路由调用（`permissions.rs` 也无 API-09-051 对应路由）；② 权限目录把 `API-09-035`（部门修改）、`API-09-050/051`（账号激活/重开）登记为“B1 已落地接口”（`permissions.rs:131-137`、`237-249`），但 `routes.rs` 无对应路由（`update_dept` 服务存在但未暴露；账号状态流转无路由）；追踪矩阵 2.9 还把 `API-09-072` 列为已落地，但无独立权限点/路由映射（仅通用 `records` 入口，且 `org_head` 无目录权限点）；③ `TECH.md:96` 声称“已落地接口请求/响应遵循公共契约”，但上文第 3 项列出多项请求字段、响应字段、幂等/版本/CSRF/ETag/错误码不符；④ `TECH.md:91` 声称前置条件拒绝写审计，实际仅鉴权拒绝与切换空间拒绝留痕；⑤ `TECH.md:185` 声称响应视图不含联系方式明文，实际 `org_employee` 详情/列表/重放返回 `phone`/`email` 明文；⑥ `TECH.md:186` 已注明重放返回当前安全视图而非原结果，但仍与 API 公共契约“重复提交返回原结果”冲突；⑦ `API-09-088` 声明落地 G28，但实现仅允许员工、要求 `org_employee:update`、改的是 `org_employee.name`（实名）且完全忽略 `avatar_id`（`handlers/iam.rs:1210-1260`、`service.rs:1084-1138`），与矩阵 G28“当前客户本人维护 extra.display_name/extra.avatar_id，不改联系人实名”相反；⑧ `API-09-018` 声明落地，但无幂等/CSRF、未轮换会话或一次性码、请求体与契约不符；⑨ `API-09-012` 声明落地但链路不可完成（见第 3 项⑧）；⑩ `TECH.md` §10 已列明未落地接口范围（其余 88/135），未发现把未实现模块整体写成完成，但上述“部分落地”细项存在虚报/错报。 |

### 8.3 阻断项与影响

| 编号 | 等级 | 位置 | 问题与影响 |
|---|---|---|---|
| B1-QA-01 | 阻断 | `crates/iam/src/org.rs:1308`、`1368`、`1397-1427`；`crates/iam/src/models.rs:123-127`；`apps/api/src/handlers/auth.rs:137-187` | 开通账号/重置密码生成挑战时丢弃原始凭据（`let (_, digest)`），仅返回 `challenge_id`/`expires_at`；完成接口必须提交原始 `token` 且字段名与契约 `proof` 不符。B1 无通知渠道，任何账号无法激活或重置密码；`create_account` 也未返回挑战编号。影响：模块 09 账号生命周期核心流程不可用；`API-09-007/011/012` 不能视为已落地。 |
| B1-QA-02 | 阻断 | `crates/iam/src/auth.rs:327-376`、`585-610` | `mfa_required=true` 账号登录仍写入有效 `iam_session` 并下发 Cookie；`authenticate` 不校验 `mfa_required`，仅登录响应 `authenticated=false`。影响：多因素认证可被绕过，已启用 MFA 的账号仍可用单因子会话访问全部授权接口；违反 API-09-008“挑战完成前不建立有效会话”与 03 正式需求 §3.2。 |
| B1-QA-03 | 阻断 | `crates/iam/src/auth.rs:476-511`；`crates/iam/src/org.rs:1888-1900` | 加载有效规则仅校验绑定时间窗、角色启用与身份域，未关联 `iam_binding.assignment_id` 对应任职的有效期/状态；绑定写入时也未要求与任职时间窗一致。影响：员工调岗/任职结束后，按任职授予的角色权限在绑定未手动撤销时继续生效；不满足“角色/任职有效”“兼职不扩大主岗范围”的授权判定次序（03 正式需求 §3.3/§3.4、TECH §5）。 |
| B1-QA-04 | 阻断 | `apps/api/src/handlers/iam.rs:1182-1193`；`crates/iam/src/service.rs:910-974`；`apps/api/src/handlers/records.rs:59-79`；`crates/db/src/audit.rs:182-212`；`crates/iam/src/service.rs:473-482` | 隔离缺口：① `GET /api/v1/portal/contexts` 无任何鉴权，员工调用返回全部未回收站点（含其他站点编码/企业名）；② `sys_audit` 列表不按站点/主体/客户过滤，绑定站点会话仍可读取其他站点审计，且可按任意 `account_id`/`object_id` 查询；③ `org_admin` 内置规则 `resource='*'` + `all_authorized` 空范围，可跨站点/主体/客户读取 `iam_member`、`sys_audit`、`cms_site` 等，超出角色默认范围。影响：跨站点/跨客户信息泄露，违反 AGENTS §5 与“强制隔离站点、签约主体、客户企业”。 |
| B1-QA-05 | 阻断 | `crates/settings/src/service.rs:364-415`；`apps/api/src/handlers/settings.rs:276-336`；`crates/iam/src/org.rs:1848-1967`、`1969-2100`、`440-540` | 审批/授权复核可绕过：① `submit_setting` 对重大参数仅判断 `approval_id.is_some()`，不校验审批单存在/已通过、复核人是否另一名有权人员、提交人是否本人；`approval_id` 无外键；`API-15-046` 路由不接受 `approval_id` 且忽略 `If-Match`/`evidence_ids`；② `create_binding` 接受任意 `approval_id` 但不校验、不要求敏感角色（如 `org_admin`）复核，也未实现“不超出可授范围”（09_020_GRANT_EXCESS）；③ `create_rule` 未实现范围/字段越权校验（09_021_RULE_SCOPE/FIELD_EXCESS）；④ `update_position_roles` 仅将 `org_admin` 标敏感，不校验调用人可分配角色/部门，不要求敏感审批。影响：高权限授予、重大配置变更、字段放开均可由单一权限人绕过复核。 |
| B1-QA-06 | 阻断 | `crates/iam/src/service.rs:566-632`；`crates/db/src/replay.rs:59-68`；`crates/core/src/authz.rs:338-400`；`docs/TECH.md:185` | 字段权限与脱敏未执行：`get_record`/`list_records`/幂等重放直接 `to_jsonb(t)` 返回整行，仅移除 `pwd_hash/token_hash/digest/secret_ref`；`org_employee.phone/email` 明文返回，`field_modes` 从未参与响应裁剪；`preview_setting` 审计存配置原值。影响：无明文权限用户可读取手机号/邮箱等敏感字段，与 03 正式需求 §3.4 字段控制及 TECH §10 声明不符。 |
| B1-QA-07 | 阻断 | `apps/api/src/extract.rs:128-149`；`apps/api/src/handlers/auth.rs:24-87`；`apps/api/src/error.rs:14-18`；全仓库检索无 `ETag`/`X-CSRF-Token` 校验 | 公共契约未落地：① 会话写操作无 `X-CSRF-Token` 校验，Cookie 未设 `Secure`（登录返回 `csrf_token` 但无处使用），存在 CSRF/降级风险，违反 API 公共契约“身份”与《技术栈方案》§141；② 所有成功响应均无 `ETag` 头；③ `POST /portal/context`、`POST /auth/logout`、`POST /staff/access-checks` 无 `Idempotency-Key`；`create_account`、`reset_account`、`revoke_session` 缺 `If-Match`；`reset_account`/`revoke_session` 缺 `reason`；④ 请求/响应字段与错误码多处不符（详见 8.2 第 3 项⑥）。影响：客户端无法按契约实现版本并发、防重放与错误处理，安全基线不完整。 |
| B1-QA-08 | 高 | `apps/api/src/handlers/iam.rs:254-288`、`291-333`、`527-569`、`633-675`、`956-991`；`apps/api/src/handlers/sites.rs:155-195` | 状态机流转幂等动作未包含动作编码：`org_dept/org_position/org_employee/org_handover/iam_role/cms_site` 的 `start_write` 使用固定 action 且 payload 不含路径动作；同一 `Idempotency-Key` + 同 reason 执行不同动作（如 A01 与 A02）会被判定为重放并返回首次结果，而不是执行新动作/报冲突。影响：状态机操作结果错误、审计与实际状态不一致。 |
| B1-QA-09 | 高 | `crates/iam/src/org.rs:964-997`；`crates/iam/src/auth.rs:162-178`；`crates/settings/src/service.rs:1035-1055`；`crates/iam/src/state.rs:72` | 状态机与矩阵不一致：① SM0905-1-A04/A05 仅改员工状态，不结束任职、不清会话（依赖前置账号停用），矩阵要求“立即停权清会话并结束任职”；② SM0909-1-A02 锁定不失效既有会话，解锁后旧会话恢复可用，矩阵要求“记录锁定截止并失效会话”；③ SM1505-1-A03 激活新版本时若存在旧 active 版本直接跳过并告警，未按矩阵“结束旧版并切换”，导致参数更新永远无法生效；④ SM0909-1-A07 重开仅有边定义，无实现。影响：离职/锁定/参数切换/账号重开行为与正式状态机矩阵不符，可能留下有效会话或无法更新配置。 |
| B1-QA-10 | 高 | `crates/iam/src/auth.rs:143-159`、`318-365`；`apps/api/src/handlers/iam.rs:1053-1117`；`crates/iam/src/service.rs:788-797`；`crates/iam/src/org.rs:736-745`；`crates/settings/src/service.rs:772` | 审计不完整/不准确：未知账号登录失败以 `result=allow` 记录；登录会话写入与审计不在同一事务；状态机/前置条件拒绝未留痕（与 TECH §5 声明相反）；`update_site` 审计遗漏 contacts/seo，`update_employee` 遗漏 phone/email，日历例外更新 before 仅 is_workday；`preview_setting` 审计保存敏感配置原值。影响：无法据审计追溯真实失败登录、权限拒绝与敏感字段变更，审计证据可信度不足。 |
| B1-QA-11 | 中 | `crates/iam/src/org.rs:1418-1426`；`apps/api/src/handlers/auth.rs:172-174` | `complete_password` 凭据错误时递增 `attempts` 与返回错误在同一事务，错误导致事务回滚，失败次数永远不增加，5 次上限失效；虽然凭据为 256 位随机值，但仍违反一次性凭据防爆破规则。影响：凭据尝试限制不生效。 |
| B1-QA-12 | 中 | `crates/iam/src/service.rs:1084-1138`；`apps/api/src/handlers/iam.rs:1210-1260`；`crates/iam/src/models.rs:197-202` | API-09-088 实现与 G28/契约相反：仅允许员工、额外要求 `org_employee:update`、修改 `org_employee.name`（实名）而非 `extra.display_name`，`avatar_id` 未校验归属/状态且被忽略，无法区分“未提交”与 `null` 清除，未校验“至少提交一项”，无 422 `09_088_AVATAR`。影响：客户本人无法使用该接口；员工可借该接口改实名；头像清除不可实现。 |
| B1-QA-13 | 中 | `docs/TECH.md:125`、`96`、`91`、`185`；`crates/core/src/permissions.rs:131-137`、`237-249`；`docs/traceability/需求追踪矩阵.md` 2.9/2.15 | 边界声明与实际不符：`TECH` 声称 SM0909-1-A07 已实现但无代码；权限目录/追踪矩阵把 API-09-035/050/051/072 列为已落地但无路由/权限映射；TECH 声称前置条件拒绝留痕、响应无联系方式明文、已落地接口遵循公共契约，均与代码不符；`API-09-088`/`API-09-018`/`API-09-012` 存在过度声明。影响：负责人/后续批次基于失真的交付清单排期与验收，可能漏补核心能力。 |
| B1-QA-14 | 中 | `crates/settings/src/service.rs:364-415`、`718-822`、`828-952`；`crates/settings/src/service.rs:261-270` | 模块 15 业务规则缺口：① 参数预览不校验参数是否登记（API-15-003 409 `15_003_PARAM`）、不校验配置键/类型/范围，任意 `param_key` 可创建版本；② 提交不校验预览归属/有效期（15_004_PREVIEW）、同键同范围重叠；③ 日历例外不校验班次时序/互不重叠、休息日仍可带班次、无锁定版本/引用复制逻辑（G19）；④ 企业初始化档案不校验时区合法性、Logo 归属/文件状态、必备项齐全即登记 `ready_at`，响应 `ready_at` 恒为当前时间（G18）。影响：配置与日历数据质量、审批前置与验收场景不满足正式需求。 |
| B1-QA-15 | 中 | `apps/api/tests/b1_integration.rs:40-44`、`1592`、`1623-1628`、`1640`；`crates/core/src/authz.rs:461` 等 | 测试质量：静默跳过（未设数据库时 7 项测试仍为 ok）、弱断言 `200 || 412`、共享单例档案依赖顺序、无意义死代码、单元测试使用 `Utc::now()`；覆盖缺口见 8.2 第 5 项。影响：CI 绿色不能证明覆盖与隔离要求，回归保护不足。 |
| B1-QA-16 | 低 | `crates/core/src/authz.rs:186-221`；`crates/iam/src/service.rs:566-608`；`crates/iam/src/service.rs:1029-1033` | 其他：`list_records` 先全表 `LIMIT 500` 再逐行鉴权，数据量大时可见记录可能被截断（可用性/正确性）；员工隔离仅校验会话站点与目标站点同时存在时的相等，目标无站点（如员工/角色/审计）或会话无站点时不做主体/客户约束；`check-separation` 仅校验 schema CREATE，未覆盖全部 DDL 权限面；`sys_audit` 触发器未覆盖 `TRUNCATE`。 |

### 8.4 复验条件（整改后逐项复核）

1. **B1-QA-01/02**：补全账号激活/重置链路（生成挑战时保留/受控投递原始凭据或改用可验证的一次性凭据机制，提供受控获取路径；`complete_password` 字段与响应/错误码对齐 API-09-012）；`mfa_required=true` 登录在完成二次验证前不得建立可用会话，`authenticate` 强制校验 MFA 状态；新增覆盖“开通→激活→登录→重置→旧会话失效”的集成测试。
2. **B1-QA-03/05**：`load_rules` 关联 `org_assignment` 有效期/员工状态（或按绑定 `assignment_id` 校验），任职结束即失权；实现 `09_020_GRANT_EXCESS`、敏感授权复核校验、`09_021_RULE_SCOPE/FIELD_EXCESS`、`update_position_roles` 可分配范围与敏感复核；重大参数提交必须校验审批单真实存在、已通过且复核人≠提交人，`If-Match`/`evidence_ids` 生效。
3. **B1-QA-04/06**：`GET /portal/contexts` 按身份授权（客户仅本人全部有效成员关系交集；员工仅授权站点/返回 403 或空集），`sys_audit` 列表/详情按站点/主体/客户/对象范围过滤；收敛 `org_admin` 内置规则至角色默认范围，移除 `resource='*'` 对 `iam_member/sys_audit` 等的无条件放行；实现字段权限裁剪，详情/列表/重放均不返回未授权手机号/邮箱明文。
4. **B1-QA-07/08**：实现 Cookie 会话写操作 `X-CSRF-Token` 校验与 `Secure` Cookie；成功响应补 `ETag`；补齐写接口 `Idempotency-Key`/`If-Match`/`reason`；修正请求/响应字段与错误码；状态机幂等 action 包含动作编码（或 payload 含 `action`），并补充同键不同动作冲突测试。
5. **B1-QA-09/10/11**：按矩阵修正 SM0905-1-A04/A05（结束任职/清会话）、SM0909-1-A02（失效会话）、SM1505-1-A03（结束旧版切换）、实现 SM0909-1-A07 或从已落地清单移除；未知账号登录审计改 `deny`；登录会话与审计同事务或明确失败补偿；补全变更前后摘要与前置条件拒绝审计；修正 `attempts` 递增事务。
6. **B1-QA-12/13/14**：按 G28/API-09-088 重做本人资料（客户本人、`extra.display_name`/`extra.avatar_id`、头像校验与清除、至少一项、不改实名）；按 G18/G19/API-15-003/004 补齐参数登记/类型校验/预览绑定/重叠检查、日历班次校验/锁定/复制、初始化档案时区/Logo/必备项校验；同步更新 `TECH.md` 与追踪矩阵，确保“已落地清单”逐项可在代码与测试中定位，删除 API-09-035/050/051/072 等无路由条目或补齐实现。
7. **B1-QA-15/16**：移除静默跳过与 `200 || 412` 弱断言，测试使用固定时钟与独立隔离库；补充越权/审计/状态机前置/Worker 到期与切换/迁移分离/并发最后管理员/审批绕过/字段脱敏/跨站审计测试；扩大 `check-separation` 检查面或补充 SQL 证明运行账号无 DDL/TRUNCATE/ALTER 权限；回退方案至少提供可执行补偿脚本并在隔离库演练。
8. **回归门槛**：整改后重新推送 `b1/platform` 并触发 CI，提供新运行编号；CI 日志须显示真实 PostgreSQL 18、迁移两次幂等、账号分离通过、全部测试（含新增用例）通过且无跳过；05 按本表逐项复验通过后方可转「已验收」。

### 8.5 未测项与限制

1. 本地无 PostgreSQL 18、Docker、C 编译器与可用 `cc`，默认 `cargo` 又因 rustup 镜像缺少 `1.100.1` 元数据失败，未能本地复跑 23 项测试与迁移；测试真实性以 GitHub Actions 真实运行日志为准（已核对提交哈希、日志与 PostgreSQL 18 容器）。
2. 未做动态渗透/模糊测试、并发竞态复现（最后管理员并发停用、参数预览 revision 竞争、Worker 并发领取）、性能压测、离线安装、备份恢复演练；相关并发与部署指标标记「未测」，不宣称达标。
3. 未对模块 09/15 全部 88/135 接口逐一验收，仅覆盖本批 `TECH.md` 声明已落地的接口、公共契约、迁移、审计、幂等与状态机；未落地接口按边界声明不纳入本次通过项。
4. 未核查 GitHub 分支保护、必需审批人等仓库设置；仅核对 refs、tag、PR 与 CI 运行状态。
5. 审计只追加的数据库层验证覆盖运行账号 `UPDATE/DELETE`（测试实测）与授权面静态核对；未实测 `TRUNCATE`/属主级 DDL 场景（运行账号按 CI 授权无 TRUNCATE，但 `check-separation` 未覆盖该面）。

### 8.6 证据命令摘要

```text
# 分支与提交
$ git rev-parse HEAD                      # 3f441edf5b09e19ce04f042d161f66eeb81443ec（b1/platform）
$ git rev-parse 3482bea                   # 3482bead8672e35b09f5aa652838df0a59a53e1a
$ git merge-base --is-ancestor origin/main HEAD && echo ok   # ok；origin/main=d8f85aa
$ git ls-remote --tags origin             # 空
$ git show --stat 3f441ed                 # 仅 docs/PROGRESS.md 2 行替换

# 文档与基线（本地实测）
$ python3 scripts/ci/check_docs.py
文档基线检查通过：13 份需求归档校验和一致；治理文档齐全；进度表/追踪矩阵/契约清单结构完整；本地链接有效。
$ (cd docs/requirements && sha256sum -c SHA256SUMS.txt)   # 13/13 OK

# CI 运行与提交一致性
$ gh run view 51543451447 --json headSha,headBranch,conclusion,event,jobs
# headSha=3482bead8672e35b09f5aa652838df0a59a53e1a, headBranch=b1/platform, conclusion=success, event=push
$ gh run view 51543892830 --json headSha,headBranch,conclusion,event,jobs
# headSha=3f441edf5b09e19ce04f042d161f66eeb81443ec, headBranch=b1/platform, conclusion=success, event=push
# 日志关键行：docker pull postgres:18 / docker create ... postgres:18 / 5432:5432
# 迁移：migrations applied（两次）；migrator=hope_migrator runtime=hope_runtime runtime_ddl=false；account separation ok
# 测试：it_15_01..it_15_03 等 7 passed；hope-core 13 passed；hope-iam 2 passed；hope-settings 1 passed；合计 23 passed / 0 failed / 0 ignored

# 本地构建尝试（环境受限，未完成）
$ RUSTUP_TOOLCHAIN=stable cargo test --workspace --offline
# error: linker `cc` not found（本地无 C 编译器；另默认 cargo 触发 rustup 1.100.1 镜像 404）
```

---

## 9 B1 平台底座第二轮复验记录（整改提交 dbeb3d2 / 台账 b89ec2a）

> 复验日期：2026-12-24（北京时间）
> 复验人：05 独立质量与安全
> 复验对象：`b1/platform` 提交 `dbeb3d2`（整改）与 `b89ec2a`（台账），基于首轮验收 `3482bea` 与 `c3ad556`；`origin/main=d8f85aa` 未变，未合并 `main`、无 tag。
> 依据：`docs/requirements/` 13 份 V1.0 文档、`AGENTS.md`、`docs/QUALITY.md` §8.3 的 16 条阻断。
> 方式：只读复核 `git diff c3ad556..dbeb3d2`、当前源码/迁移/回退脚本、CI 运行与日志；本地执行文档与基线校验。未修改实现代码，仅追加本记录并单独提交。
> 环境：同 §8；本地仍无 PostgreSQL/Docker/`cc`，测试实测证据来自 GitHub Actions 真实 PostgreSQL 18 日志。

### 9.1 结论

**不通过（复验未通过，维持「待验收」，暂不可转「已验收」）。** 16 条阻断中：

- **完全关闭 6 条**：B1-QA-08（幂等动作码）、B1-QA-11（凭据尝试次数）、B1-QA-12（API-09-088/G28）、B1-QA-14（参数登记/审批/Worker 切换/日历/档案）、B1-QA-15（测试静默跳过/弱断言）、B1-QA-16（列表截断/权限面/TRUNCATE/回退演练）。
- **主体通过（有保留）2 条**：B1-QA-03（任职有效期/可授范围，保留兼职范围解析与 full_admin 说明）、B1-QA-09（SM0905/0909/1505 与 A07，保留 A02/A03 分配池/接单资格副作用与 TECH 描述）。
- **部分关闭、仍含残余阻断 8 条**：B1-QA-01、02、04、05、06、07、10、13。关键残余问题不是文档瑕疵，而是安全/授权/审计实质：

1. **MFA 证明与密码重置/激活凭据直接返回给调用方**：`login` 对 `mfa_required` 账号把 `proof` 放在登录响应中返回（`apps/api/src/handlers/auth.rs:92-101`、`crates/iam/src/auth.rs:438-493`），拿到口令的人可直接完成 MFA，第二因子形同虚设；`create_account`/`issue_reset_challenge` 把 `proof` 返回给管理员（`crates/iam/src/org.rs:1508-1556`、`1580-1615`），管理员可代设密码，违反 API-09-011“管理员不能代设密码”和 03 正式需求 §3.2“员工核实身份后自行设置密码”。
2. **审批单未绑定目标对象/动作且可重复使用**：`validate_approval` 与 `validate_setting_approval` 仅校验资源类型、状态、申请人、复核人，不校验 `wf_instance.object_id/action/source_version`，也不标记已使用；同一张已通过审批可跨不同账号绑定、不同规则、不同参数版本反复使用（`crates/iam/src/service.rs:1276-1356`、`crates/settings/src/service.rs:491-556`）。同时 B1 无创建/审批 `wf_instance` 的接口，测试均通过 SQL 直接造审批单（`b1_integration.rs:709-734`），真实 HTTP 链路下敏感操作无法正常完成。
3. **org_admin 可绕过内置规则收敛重新扩权**：`check_rule_grant` 对持有 `iam_account:binding` 全量空范围规则的账号直接放行（`crates/iam/src/service.rs:1540-1552`），`create_rule` 仅在 `resource=="*"` 或字段 `full` 时要求复核（`crates/iam/src/org.rs:2530-2549`）；org_admin 可新建 `iam_member`/`sys_audit` 等具体资源的 allow 规则，不经复核即恢复被迁移移除的越界权限。
4. **审计范围仍存在跨主体/跨客户泄露面**：审计 SQL 的实体谓词放行 `entity_id IS NULL`（`crates/db/src/audit.rs:218-222`），而 `logout`、`revoke_session`、`complete_password`（dummy principal 无 entity）及登录失败早期事件未写实体范围（`crates/iam/src/auth.rs:750-765`、`811-830`；`apps/api/src/handlers/auth.rs:267-304`），实体 A 的审计员可读取实体 B 的这些事件；内置 `auditor` 仍保留 `iam_member` list/read 全量规则（迁移 `20261224000100_b1_platform.sql:551-561` 未在整改迁移中收敛），且员工侧 `isolation_ok` 不校验 `customer_id`（`crates/core/src/authz.rs:246-260`），审计员可跨客户读取客户成员。
5. **审计仍写联系方式明文**：`create_site`/`update_site` 审计把 `contacts` 原样写入 `sys_audit.changes`（`crates/iam/src/service.rs:797-804`、`870-881`），与 `TECH.md:154`“审计差异不含联系方式明文”不符；`sys_entity.legal_no/billing` 也不在字段裁剪范围。
6. **文档与边界仍虚报/过期**：`TECH.md` §9 仍写“23 项总计/7 项集成测试”及已不存在的旧用例名（`TECH.md:158-166`），§10 仍把“多因素”列为未实现（`:182`）且称“审计/响应不含联系方式明文”（`:185`）；追踪矩阵仍引用旧测试名（`docs/traceability/需求追踪矩阵.md:209`、`314-315`）。实际为 8 集成 + 16 单元 = 24 项（CI 日志实测）。

### 9.2 逐条复验结果（B1-QA-01 ~ 16）

| 编号 | 复验结果 | 核对证据与残余说明 |
|---|---|---|
| B1-QA-01 | **部分关闭（残余阻断）** | 已修：`CompletePassword` 字段改为 `proof`（`models.rs:123-129`），响应含 `completed: true`（`org.rs:1736-1740`），错误码 `09_012_RESET_INVALID`/`09_012_PASSWORD_POLICY`；`create_account`/`reset` 支持 `If-Match`、`reason` 并返回 `challenge_id`/`proof`；错误 proof 的 `attempts+1` 已落库（测试 `it_09_01` 实测 attempts=1→2）；密码策略与旧会话失效已测。残余：`proof` 直接返回给管理员（`org.rs:1550-1556`、`1610-1615`），管理员可自行完成激活/重置，违反“管理员不能代设密码”；B1 无受控投递渠道且 `TECH.md` 未记录该偏离。 |
| B1-QA-02 | **部分关闭（残余阻断）** | 已修：`mfa_required` 登录不创建 `iam_session`、不下发 Cookie，返回 `challenge_id`/`proof`；新增 `POST /auth/sessions/verify`（`routes.rs:16`、`handlers/auth.rs:116-198`）；会话新增 `mfa_verified`，`authenticate` 强制校验（`auth.rs:1031-1037`）；挑战一次性、错误 proof 409、重复使用 409、旧会话锁定失效均测试通过（`it_09_01`）。残余：MFA `proof` 随登录响应返回给口令持有人（`handlers/auth.rs:98`、`auth.rs:482-493`），攻击者仅凭口令即可完成“第二因子”，MFA 未形成独立因子；`TECH.md:182` 仍将多因素列为未实现。 |
| B1-QA-03 | **通过（有保留）** | 已修：`load_rules_in` 关联 `org_assignment`，校验任职时间窗与员工状态 `active/leave`（`crates/iam/src/auth.rs:861-905`）；`create_binding` 校验绑定时间窗落在任职有效期内（`org.rs:2281-2316`）；实现 `caller_can_grant_role`、`check_rule_grant`、`caller_can_manage_dept`（`service.rs:1390-1595`）；测试以时钟推进验证任职结束后权限失效（`b1_integration.rs:1461-1523`）、有限权限绑定 org_admin 被 422 拒绝（`:1933-1988`）、规则/字段越权 422（`:1990-2080`）。保留：兼职任职的 `dept` 范围仍按主岗部门解析（`authz.rs:315-320`），未按绑定所属任职部门解析；`caller_can_grant_role` 的 `full_admin` 判定见 B1-QA-05 残余。 |
| B1-QA-04 | **部分关闭（残余阻断）** | 已修：`GET /portal/contexts` 客户仅本人全部有效成员关系、员工按站点规则/会话站点过滤（`service.rs:989-1086`，测试 `:1598-1639`）；整改迁移移除 org_admin 通配及 `iam_member/sys_audit/portal` 规则（`20261224000200_b1_remediation.sql` §7），测试验证纯 org_admin 读成员/审计 403（`:1250-1307`）；`sys_audit` 列表/详情按站点/主体/客户过滤且越界详情 404（`handlers/records.rs:49-57`、`69-89`、`119-139`、`db/audit.rs:218-290`；测试 `:1698-1812`）。残余：① 审计实体谓词 `entity_id IS NULL` 放行，`logout`/`revoke_session`/`complete_password` 与早期登录失败事件无实体范围，可跨主体被审计员读取（见 9.1-4）；② 内置 `auditor` 仍可 `iam_member` list/read，且员工 `isolation_ok` 不校验 `customer_id`，审计员可跨客户读取成员；③ `org_admin` 仍保留 `cms_site` 全量规则且可通过 `create_rule` 自扩权（见 B1-QA-05）；④ `switch_context` 仍只更新当前会话 `site_id/member_id`，未按 G08 轮换会话/一次性码，也未清空旧视图上下文（`service.rs:1154-1163`）。 |
| B1-QA-05 | **部分关闭（残余阻断）** | 已修：新增 `wf_instance` 与自审 CHECK（`20261224000200_b1_remediation.sql`）；`validate_approval` 校验审批存在、`approved`、申请人=当前操作人、复核人≠申请人且为在职有权的 staff（`service.rs:1276-1356`、`settings/service.rs:491-556`）；`create_binding` 敏感角色（org_admin/岗位敏感标记）必须审批；`create_rule` 通配/字段 full 必须审批；`update_position_roles` 校验可维护部门/可授角色并敏感审批；测试覆盖无审批/伪造/未通过/自审/无权复核/可授范围/规则与字段越权/岗位敏感（`it_09_03`）。残余：① `validate_approval`/`validate_setting_approval` 未校验 `wf_instance.object_id`、`action`、`source_version`，审批单不绑定目标且无“已使用”标记，可跨对象/重复使用（测试 helper 的 `object_id` 为随机 UUID 仍通过，`b1_integration.rs:709-734`）；② B1 无创建/审批 `wf_instance` 的接口，审批只能由 SQL 造数；③ `create_rule` 对具体资源（如 `iam_member`/`sys_audit`）不要求复核，`check_rule_grant` 对 `full_admin` 直接放行，org_admin 可自扩权；④ `effect=deny` 在 `check_rule_grant` 直接放行（`service.rs:1535-1537`），低权限规则管理员可对高权限角色建禁止规则。 |
| B1-QA-06 | **部分关闭（残余阻断）** | 已修：`apply_field_modes` 默认掩码 `phone/mobile/email/contact/contacts`，仅 `full` 返回明文（`authz.rs:451-490`）；`get_record`/`list_records`/幂等重放均应用（`service.rs:668-701`、`db/replay.rs:49-53`）；`preview_setting` 对敏感参数只返回/审计 `[REDACTED]`（`settings/service.rs:438-444`、`654-682`）；测试验证默认掩码、full 需审批、重放掩码、敏感参数审计无明文（`it_09_02`、`it_15_02`）。残余：① `create_site`/`update_site` 审计仍写 `contacts` 原文（`service.rs:797-804`、`870-881`）；② `apply_field_modes` 仅覆盖 5 个顶层键，`legal_no`、`billing`、`branding/seo` 内嵌联系方式等未纳入字段策略；③ 重放恒按默认掩码，不按当前字段权限重算（保守但非“按当前权限重放”）。 |
| B1-QA-07 | **部分关闭（有保留）** | 已修：CSRF 中间件校验 Cookie 会话写操作的 `X-CSRF-Token`，Bearer 豁免，Cookie 增加 `Secure`（`middleware.rs:53-77`、`handlers/auth.rs:24-26`），测试无 CSRF 403/有 CSRF 200（`it_09_01`）；`ApiOk` 按 `data.row_version` 输出 `ETag`（`error.rs:15-31`），测试 get/patch 校验；`logout`/`portal/context`/`access-check` 补幂等键，`create_account`/`reset`/`revoke_session` 补 `If-Match`/`reason`；`proof`/`member_id`/`completed`/`revoked_at` 与主要错误码修正（`09_018_CONTEXT_DENIED`、`15_128_*`、`15_129_*`、`09_085_*` 等）。残余：① 创建类响应（部门/岗位/角色/规则/站点/主体/字典/日历/预览）只返回 id、无 `row_version`，`ApiOk` 不输出 `ETag`，与“单对象成功响应含 ETag”仍有差距（`handlers/iam.rs:74` 等）；② `verify_mfa`/`logout` 的业务事务在服务内部用 `pool` 另起并提交（`handlers/auth.rs:145-172`、`217-240`），与 `start_write` 幂等事务分离，若 `finish_write` 失败会留下业务副作用与 `accepted` 凭据；③ `switch_context` 未轮换会话（见 B1-QA-04）；④ `me_view` 对禁止规则的判断仍只认 `AllAuthorized` 范围（`service.rs:1610-1616`），指定范围禁止不会从 `auth/me` 权限列表剔除。 |
| B1-QA-08 | **通过** | 全部状态机流转 handler 的幂等 `action` 已含动作码（`org_dept/org_position/org_employee/org_handover/org_handover_item/iam_role/iam_account/cms_site/sys_entity/sys_setting/sys_dict_item` 的 `format!("...:{act}")`，见 `handlers/iam.rs:296/339/583/645/704/943/1135`、`handlers/sites.rs:148`、`handlers/settings.rs:118/319/499`），payload 也含 `action`；测试同键同 reason 先 A01 后 A02 成功执行新动作、再同动作重放返回 `replayed:true`（`b1_integration.rs:2204-2240`）。 |
| B1-QA-09 | **通过（有保留）** | 已修：SM0905-A04/A05 离职时结束全部有效任职、停用账号、撤销会话、递增代次，并校验最后管理员（`org.rs:1034-1200`，测试 `:2242-2290`）；SM0909-A02 锁定同时撤销既有会话并递增 `auth_epoch`（`auth.rs:291-305`，测试 `:1170-1202`）；SM1505-A03 Worker 先结束同键旧 active 再激活新版本并写审计（`settings/service.rs:1598-1686`，测试 `:2768-2822`）；SM0909-A07 重开已实现 `POST /actions/iam-account/{id}/sm0909-1-a07`，重新签发激活挑战并可完成激活（`handlers/iam.rs:926-989`、`org.rs:1755-1886`，测试 `:2351-2398`）。保留：SM0905-A02 休假未实现矩阵“移出分配池”（`accepts_lead/on_duty` 未调整），A03 返岗未实现“重算接单资格”（`org.rs:1022-1033`）；`TECH.md:122` 仍写 A04/A05“需先停用账号”，与现实现（自动停用）描述不一致。 |
| B1-QA-10 | **部分关闭（残余阻断）** | 已修：未知账号登录改为 `record_denied`（`auth.rs:197-214`）；登录成功/失败与锁定在同一事务写会话与审计（`auth.rs:279-329`、`413-539`）；`record_rejection` 对 409/412/422/428 写拒绝审计，`svc_try!` 在多数 handler 接入（`handlers/mod.rs:159-220`）；`update_site` 补 contacts/seo、`update_employee` 补脱敏 phone/email、日历例外 before 补完整 shifts、`preview_setting` 敏感值脱敏；`sys_audit` 增加 `BEFORE TRUNCATE` 触发器（迁移 §1），测试实测迁移账号 TRUNCATE 失败（`it_15_04`）。残余：① `logout`/`revoke_session` 审计未调用 `with_scope`（`auth.rs:750-765`、`811-830`），`complete_password` 使用无 entity 的 dummy principal（`handlers/auth.rs:267-304`），登录失败早期事件 entity 为空，叠加审计谓词 `entity_id IS NULL` 放行导致跨主体可见；② `create_site`/`update_site` 审计写 contacts 原文（见 B1-QA-06）；③ `verify_mfa`/`logout` 幂等与业务非同一事务（见 B1-QA-07）；④ `record_rejection` 仅覆盖接入 `svc_try!` 的路径，若某服务错误在 handler 外提前返回则不留痕。 |
| B1-QA-11 | **通过** | `complete_password` 对 `09_012_RESET_INVALID` 错误路径通过 `fail_write` 提交 `attempts+1` 与幂等失败标记（`handlers/auth.rs:315-325`、`handlers/mod.rs:90-114`）；`verify_mfa` 错误 proof 先提交 `attempts+1` 再返回 409（`auth.rs:610-626`）；测试验证 attempts=1→2 且 5 次上限逻辑（`it_09_01`）。 |
| B1-QA-12 | **通过** | API-09-088 重做为仅客户本人维护 `iam_member.display_name/avatar_id`（`service.rs:1183-1269`、`handlers/iam.rs:1449-1497`），不修改 `org_employee.name`；`MeProfile` 用双 Option 区分“未提交/ null 清除/ 绑定”（`models.rs:214-229`）；校验至少一项、`If-Match`、头像 `sys_file.status=ready` 且 `owner_id=本人`（`09_088_AVATAR`）；测试覆盖空提交/缺版本/员工调用/改名/未就绪/非本人/设置/清除/审计（`it_09_04` 全文）。 |
| B1-QA-13 | **部分关闭（有保留）** | 已修：`TECH.md` 增补 API-09-035 路径与 API-09-072 目录（`TECH.md:100`、`114`），权限目录移除 API-09-050、新增 072（`permissions.rs`）；追踪矩阵补充 027/051、修正审计查询 API 编号（`需求追踪矩阵.md:209-214`）；A07 已真实实现。残余：`TECH.md:158-166` 仍写“23 项总计/7 项集成测试”及已不存在的旧用例名（实际 8 集成 + 16 单元 = 24，CI 实测）；`TECH.md:182` 仍将“多因素”列为未实现（实际已实现 API-09-009/verify）；`TECH.md:185` 仍称“审计/响应视图不含联系方式明文”（`cms_site` 审计仍含 contacts 明文）；`TECH.md:122` 与现离职实现不一致；追踪矩阵 `:209`、`:314-315` 仍引用旧用例名（`it_09_02_dept_employee_state_and_audit`、`it_09_04_state_guards`、`it_15_02_settings_dict_calendar_site_worker`）。 |
| B1-QA-14 | **通过（有保留）** | 已修：参数登记 `PARAMS` + 类型/范围校验（`settings/service.rs:270-436`），未登记 409 `15_003_PARAM`、敏感值仅允许凭据引用；预览绑定操作者与 30 分钟 TTL、同键同范围重叠校验（`submit_setting:694-816`）；重大参数审批校验（见 B1-QA-05 残余）；`API-15-046` 动作提交校验 `If-Match`/`reason`/`evidence_ids`；Worker 到期 A04/A05 与切换 A03（`:1524-1691`）；日历时区/班次重叠/休息日无班次/锁定/新版本复制例外（`:1095-1340`）；初始化档案时区/Logo 归属/主体/版本冲突/ready_at 保留（`:1346-1500`）；测试覆盖 `it_15_02`、`it_15_03`。保留：`preview_setting` 的 revision 取 `MAX+1` 未加锁，并发预览可能撞唯一约束；`validate_evidence` 只校验 `sys_file` 存在，不校验归属/状态；`approval` 未绑定对象（B1-QA-05）。 |
| B1-QA-15 | **通过（有保留）** | 已消除静默跳过：`TestEnv::setup` 对 `ADMIN_DATABASE_URL`/`MIGRATE_DATABASE_URL`/`DATABASE_URL` 缺失直接 `expect` 失败（`b1_integration.rs:238-245`），每个用例创建独立库并清理（`:247-288`、`:405-415`）；无 `#[ignore]`、无 `assert!(status==200 || 412)` 类弱断言；8 个集成用例覆盖账号生命周期/MFA/CSRF/ETag、权限隔离/审计/字段、授权审批/状态机/并发最后管理员、参数/Worker、日历/档案、G28、迁移分离/审计只追加/回退演练；CI 实测 8+13+2+1=24 项通过。保留：少量 `let _ =` 未使用变量（`:1524`、`:1836-1837`）；`it_09_02` 审计站点断言允许 `site_id` 为 null（`:1758-1763`），掩盖了 B1-QA-04/10 的无范围审计行；未测到审批单跨对象复用、org_admin 自扩权、auditor 跨客户读成员等残余场景。 |
| B1-QA-16 | **通过（有保留）** | 已修：`list_records` 去掉 `LIMIT 500`，改为全量候选逐对象鉴权（`service.rs:649-675`）；`check-separation` 增加 `runtime_privilege_violations`，校验 schema CREATE、库 CREATE、表属主、TRUNCATE/TRIGGER/REFERENCES（`db/migrate.rs:30-78`、`apps/migrate/src/main.rs:101-117`），CI 输出 `violations=0`；新增 `BEFORE TRUNCATE` 触发器；`it_15_04` 在隔离库真实执行回退脚本、验证列/表/org_admin 规则恢复并重新迁移成功（`:3524-3563`）。保留：`list_records` 全量加载并逐行查询 `load_target`，大数据量下性能/内存风险未评估；回退脚本未演练“含业务数据的库保留数据”场景，仅验证结构回退与重新迁移。 |

### 9.3 残余阻断与影响

| 编号 | 等级 | 位置 | 问题与影响 |
|---|---|---|---|
| B1-R01 | 阻断 | `apps/api/src/handlers/auth.rs:92-101`；`crates/iam/src/auth.rs:438-493` | MFA 挑战 `proof` 随登录响应返回给口令持有人，攻击者仅凭口令即可调用 `/auth/sessions/verify` 完成验证；MFA 未形成独立第二因子，违反 03 正式需求 §3.2“多因素验证”与 API-09-008“二次挑战”。 |
| B1-R02 | 阻断 | `crates/iam/src/org.rs:1508-1556`、`1580-1615` | 开通账号与密码重置的原始 `proof` 返回给发起管理员，管理员可自行完成激活/重置并设置他人密码，违反 API-09-011“管理员不能代设密码”、03 §3.2“员工核实身份后自行设置密码”。 |
| B1-R03 | 阻断 | `crates/iam/src/service.rs:1276-1356`；`crates/settings/src/service.rs:491-556`；`migrations/20261224000200_b1_remediation.sql`（`wf_instance`） | 审批单未绑定 `object_id/action/source_version` 且无一次性使用标记，已通过审批可跨账号绑定、跨规则、跨参数版本重复使用；B1 无审批创建/决定接口，测试以 SQL 造数，真实链路敏感操作不可完成或可被复用绕过。 |
| B1-R04 | 阻断 | `crates/iam/src/service.rs:1540-1552`；`crates/iam/src/org.rs:2530-2549`；`migrations/20261224000200_b1_remediation.sql` §7 | org_admin 的 `check_rule_grant` 走 `full_admin` 直接放行，`create_rule` 对具体资源 allow 不要求复核；org_admin 可新建 `iam_member`/`sys_audit` 等规则恢复被移除的越界权限，未经另一名有权人员复核，违反“不能自行扩大授权边界”。 |
| B1-R05 | 阻断 | `crates/db/src/audit.rs:218-222`；`crates/iam/src/auth.rs:750-765`、`811-830`；`apps/api/src/handlers/auth.rs:267-304` | 审计实体谓词放行 `entity_id IS NULL`；`logout`/`revoke_session`/`complete_password` 与登录失败早期事件无实体范围，实体 A 的审计员可读取实体 B 的会话注销/密码完成/失败登录事件；审计隔离未真正按主体闭合。 |
| B1-R06 | 阻断 | `crates/core/src/authz.rs:246-260`；`migrations/20261224000100_b1_platform.sql:551-561`（auditor 规则未收敛） | 员工侧 `isolation_ok` 不校验 `customer_id`，内置 `auditor` 仍拥有 `iam_member` list/read 全量规则；审计员可跨客户读取客户成员档案，违反客户企业隔离与审计人员最小权限（03 §3.3/§3.4、AGENTS §5）。 |
| B1-R07 | 阻断 | `crates/iam/src/service.rs:797-804`、`870-881`；`docs/TECH.md:154`、`185` | `cms_site` 创建/修改审计把 `contacts`（含手机号/地址）原文写入 `sys_audit.changes`，与 `TECH.md`“审计差异不含联系方式明文”声明冲突；字段裁剪未覆盖 `legal_no/billing` 及内嵌联系方式。 |
| B1-R08 | 中 | `apps/api/src/error.rs:15-31`；`apps/api/src/handlers/iam.rs:74` 等；`apps/api/src/handlers/auth.rs:145-172`、`217-240`；`crates/iam/src/service.rs:1154-1163` | 创建类响应无 `row_version`/`ETag`，未完全满足单对象成功响应契约；`verify_mfa`/`logout` 业务事务与幂等事务分离；`switch_context` 未轮换会话/未按 G08 一次性码切换，切换后旧视图/上下文未清空。 |
| B1-R09 | 中 | `docs/TECH.md:122`、`158-166`、`182`、`185`；`docs/traceability/需求追踪矩阵.md:209`、`314-315` | 文档仍写 23 项/7 集成/旧用例名、将已实现的 MFA 列为未实现、声称审计无联系方式明文；追踪矩阵仍引用不存在的旧测试名，边界声明与实际不一致。 |
| B1-R10 | 低 | `crates/iam/src/org.rs:1022-1033`；`crates/settings/src/service.rs:597-608`；`crates/settings/src/service.rs:558-577`；`crates/iam/src/service.rs:1610-1616` | SM0905-A02/A03 未实现“移出分配池/重算接单资格”；预览 revision `MAX+1` 无并发锁；证据校验只查存在不查归属/状态；`me_view` 仅对 AllAuthorized 禁止规则剔除权限点。 |

### 9.4 回归确认（原通过项与工程基线）

| 项 | 回归结果 | 证据 |
|---|---|---|
| 分支/提交 | 通过 | `origin/b1/platform=b89ec2a`，父提交 `dbeb3d2`，其父 `c3ad556`（首轮验收记录）；`origin/main=d8f85aa` 为祖先，未合并 `main`；`git ls-remote --tags origin` 为空。 |
| CI 运行一致性 | 通过 | `gh run view 51555361285`：`headSha=dbeb3d245be83ca162e0152f42c7a4df24f0b5ae`、`headBranch=b1/platform`、`conclusion=success`；`gh run view 51555986659`：`headSha=b89ec2a07ab68c0839e59e8b2905083eeb37aa0d`、`success`；两轮均真实拉取/启动 `postgres:18`，执行两次迁移、账号分离、fmt/clippy/build/test。 |
| 测试真实性与数量 | 通过（以 CI 实测为准） | 两轮日志均显示 `8 passed`（集成）、`13 passed`（hope-core）、`2 passed`（hope-iam）、`1 passed`（hope-settings），合计 **24 项**、`0 failed/0 ignored`；8 个集成用例逐项列出（`it_09_01..it_09_04`、`it_15_01..it_15_04`）。`TECH.md:158-166` 仍写 23 项/7 集成/旧名称，属文档未同步（B1-R09）。 |
| 迁移与回退演练 | 通过（有保留） | 新迁移 `20261224000200_b1_remediation.sql` 只追加、不修改已发布迁移；CI 输出 `migrations applied` 两次、`migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`、`account separation ok`；`it_15_04` 在隔离库真实执行 `scripts/db/b1_remediation_rollback.sql`，验证 `mfa_verified`/`sys_file` 移除、org_admin 原规则恢复、重新迁移成功；审计 `UPDATE/DELETE` 运行账号失败、`TRUNCATE` 迁移账号被触发器拒绝。保留：回退未在含业务数据的库演练；新增迁移对既有 `iam_session.mfa_verified=false` 会使存量会话失效，需在发布说明中提示。 |
| 文档与基线 | 通过 | 本地 `python3 scripts/ci/check_docs.py` 通过；`sha256sum -c SHA256SUMS.txt` 13/13 OK；本记录仅追加 `docs/QUALITY.md`。 |

### 9.5 复验条件（关闭残余阻断后方可转已验收）

1. **B1-R01/R02**：MFA 挑战 `proof`、账号激活/重置 `proof` 不得在登录/管理员响应中返回；B1 无外部渠道时，至少应改为服务端受控交付（如独立本地投递/一次性兑换端点仅对目标本人开放、管理员不可见），并补充“管理员无法取得 proof”“仅口令无法完成 MFA”的负向测试；同步更新 `TECH.md` 边界说明。
2. **B1-R03**：审批单校验 `object_id`、`action`、`source_version` 与目标一致，增加一次性使用标记/状态迁移（已用于目标后不可复用）；明确 B1 无审批接口时的边界声明与受控造数流程，或提供最小审批创建/决定入口；补充跨对象复用、重复使用被拒测试。
3. **B1-R04**：取消 `full_admin` 对规则授予的无条件放行（或至少要求敏感资源/扩大边界走复核），`create_rule` 将 `iam_member`、`sys_audit`、`iam_account` 等敏感资源/跨主体客户范围纳入复核范围，禁止授权人超出自身当前有效规则边界；补充 org_admin 自扩权被拒测试。
4. **B1-R05/R06**：审计实体谓词改为 `entity_id = $7 OR (entity_id IS NULL AND account_id = $9)`，并为 `logout`/`revoke_session`/`complete_password`/登录失败事件写入站点/主体/客户范围；收敛 `auditor` 的 `iam_member` 规则或按客户范围过滤，员工侧 `isolation_ok` 对 `customer_id` 增加隔离判定；补充跨主体无范围审计、auditor 跨客户成员访问被拒测试。
5. **B1-R07**：`create_site`/`update_site` 审计对 `contacts` 做脱敏或仅存摘要；字段策略覆盖 `legal_no`、`billing` 及内嵌联系方式；补充审计无明文测试。
6. **B1-R08**：创建类响应补 `row_version` 或统一输出 `ETag`；`verify_mfa`/`logout` 将业务写入并入 `start_write` 同一事务（或明确失败补偿）；`switch_context` 按 G08 轮换会话/一次性码并清空旧上下文；`me_view` 对指定范围禁止规则正确剔除权限点。
7. **B1-R09/R10**：同步 `TECH.md` §9/§10 的测试数量、用例名、MFA/审计边界；修正追踪矩阵旧用例名；补齐 SM0905-A02/A03 分配池/接单资格副作用或从“与矩阵一致”表述中移除；预览 revision 并发加锁；证据校验归属/状态。
8. **回归门槛**：整改后重新推送并触发 CI，提供新运行编号；05 对 B1-R01~R10 逐项复验通过、且原有通过项无回归，方可由负责人决定是否转「已验收」。当前状态建议维持「待验收」，不转「已验收」。

### 9.6 未测项与限制

1. 本地无 PostgreSQL/Docker/`cc`，未能本地复跑 24 项测试与回退演练；本轮实测证据来自 CI 真实 PostgreSQL 18 日志（已核对提交哈希、日志与测试名称）。
2. 未做动态渗透、并发审批复用/org_admin 自扩权复现、跨客户成员实际请求复现（以上残余项基于源码与测试缺口静态确认）；未做性能压测、备份恢复、离线安装演练。
3. 未对全部 88/135 接口逐项验收；仅复核本批声明落地接口、首轮 16 条阻断、公共契约与迁移回退。
4. 未核查 GitHub 分支保护/必需审批人等仓库设置；仅核对 refs、tag 与 CI 运行状态。

### 9.7 证据命令摘要

```text
# 提交与分支
$ git log --oneline -4 origin/b1/platform
# b89ec2a B1: 进度台账回写为待验收（整改提交 dbeb3d2，CI 51555361285，16 条阻断待 05 复验）
# dbeb3d2 B1 后端整改：修复 05 验收 16 条阻断（QUALITY.md §8.3）
# c3ad556 B1: 独立验收记录（不通过，含阻断项与复验条件）
$ git merge-base --is-ancestor origin/main HEAD && echo ok   # ok；origin/main=d8f85aa
$ git ls-remote --tags origin                                # 空

# CI（两轮均 success，真实 postgres:18）
$ gh run view 51555361285 --json headSha,headBranch,conclusion,event
# headSha=dbeb3d245be83ca162e0152f42c7a4df24f0b5ae, headBranch=b1/platform, conclusion=success, event=push
$ gh run view 51555986659 --json headSha,headBranch,conclusion,event
# headSha=b89ec2a07ab68c0839e59e8b2905083eeb37aa0d, headBranch=b1/platform, conclusion=success, event=push
# 日志：docker pull postgres:18 / migrations applied ×2
#       migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0 / account separation ok
#       test result: 8 passed（集成：it_09_01..04、it_15_01..04）；13 passed（core）；2 passed（iam）；1 passed（settings）
#       合计 24 passed / 0 failed / 0 ignored

# 文档与基线（本地）
$ python3 scripts/ci/check_docs.py   # 通过
$ (cd docs/requirements && sha256sum -c SHA256SUMS.txt)   # 13/13 OK
```

---

## 10 B1 平台底座第三轮复验记录（整改提交 d735439 / 台账 da2262d）

> 复验日期：2026-12-24（北京时间）
> 复验人：05 独立质量与安全
> 复验对象：`b1/platform` 提交 `d735439`（第三轮整改）与 `da2262d`（台账），父提交 `0bca251`（第二轮复验记录）；`origin/main=d8f85aa` 未变，未合并 `main`、无 tag。
> 依据：`docs/requirements/` 13 份 V1.0 文档、`AGENTS.md`、`docs/QUALITY.md` §9.3 的 B1-R01~R10 与负责人特批边界（MFA/激活重置带外投递且响应不返回 proof；审批仅消费侧绑定 object_id/action/source_version 并一次性消费，创建/决定接口留 B4；org_admin 去 full_admin 短路并禁重建 iam_member/sys_audit）。
> 方式：只读复核 `git diff 0bca251..d735439`、当前源码/迁移/回退脚本、CI 运行与日志；本地执行文档/基线校验。未修改实现代码，仅追加本记录并单独提交。
> 环境：同 §8/§9；本地仍无 PostgreSQL/Docker/`cc`，测试实测证据来自 GitHub Actions 真实 PostgreSQL 18 日志。

### 10.1 结论

**有条件通过（B1-R01~R07 核心阻断已关闭；但发现 2 项验收前必须关闭的残余，当前不建议直接转「已验收」，维持「待验收」）。**

- **R01~R07 逐项关闭**：带外投递响应不含 proof；审批消费侧绑定对象/动作/原版本并一次性消费（`FOR UPDATE` + 条件更新）；org_admin 取消 full_admin 短路且无法重建 `iam_member/sys_audit` 规则；审计实体谓词不再放行无主体行，logout/revoke/complete_password/登录失败均写实体/客户范围；auditor 移除 `iam_member` 规则且员工隔离校验客户归属；站点审计 contacts 脱敏、字段策略覆盖 `legal_no/billing` 及内嵌账号；创建类响应补 `row_version`/ETag，`verify_mfa`/`logout` 与幂等同事务，`switch_context` 轮换会话使旧令牌立即失效。
- **R08~R10 已回归**：SM0905 休假移出分配池/返岗重算接单资格、参数预览 `pg_advisory_xact_lock`、证据归属/ready 校验、`me_view` 对任意范围禁止规则剔除权限点、`TECH.md` §3/§5/§6/§8/§9/§10 与追踪矩阵旧用例名已同步。
- **测试与 CI 真实**：CI `51568634249`（`d735439`）与 `51568942530`（`da2262d`）均 success；真实 `postgres:18` 启动，迁移连续两次 `migrations applied`、`violations=0`、`account separation ok`；实测 8 集成 + 13 core + 2 iam + 1 settings = **24 项**通过、0 失败/0 忽略；无 `#[ignore]`、无 `||` 弱断言、无静默跳过。
- **新发现残余**：① `POST /portal/context` 的响应体仍包含新 `session_token`（`service.rs:1238-1246` + `handlers/iam.rs:1477-1497`），破坏 HttpOnly 会话凭据边界并与 API-09-018 响应字段不符（B1-R11，阻断）；② 审批复核人授权查询只校验资源/动作，不校验复核人规则范围/主体/任职有效期（`service.rs:1433-1461`、`settings/service.rs:569-593`），受限复核人可跨范围复核（B1-R12，高）；另有 B1-R13~R16 中低风险记录。

### 10.2 B1-R01~R10 逐条结果

| 编号 | 结果 | 核对证据与残余说明 |
|---|---|---|
| B1-R01（MFA 带外投递） | **关闭（有边界说明）** | 已修：登录 `mfa_required` 响应仅返回 `challenge_id/expires_at/authenticated=false`，不下发会话 Cookie（`handlers/auth.rs:82-112`）；proof 经 `DeliveryAdapter::deliver` 投递（`auth.rs:246-560`、`delivery.rs:9-65`），测试从 `sys_delivery_outbox` 读取并断言响应/审计不含 proof、仅凭口令空 proof 409（`b1_integration.rs:1092-1160`）；`sys_delivery_outbox` 不在 `table_for_resource` 白名单（`service.rs:611-636`），无任何 HTTP 读取入口。边界：默认 `OutboxDelivery` 将 proof 明文写入 outbox（`delivery.rs:46-64`、迁移 `0003:11-26`），本地/CI 模拟渠道，生产必须替换适配器并清理/保护 outbox；数据库/DBA 层可读，非 HTTP 调用方不可读；`TECH.md:159/189` 已声明。 |
| B1-R02（激活/重置 proof） | **关闭（有边界说明）** | 已修：`create_account` 响应仅 `account_id/id/row_version/expires_at`（`org.rs:1565-1616`）；`issue_reset_challenge` 响应仅 `expires_at`（`org.rs:1619-1689`）；`reopen_account` 响应无 proof/challenge_id；`CompletePassword` 使用 `proof`、响应 `completed:true`、错误码 `09_012_*`、失败 attempts 落库；测试断言管理员响应无 proof/challenge_id、审计无 proof 明文、错误 proof 后 attempts 递增（`b1_integration.rs:881-996`、`1039-1064`）。边界同 B1-R01：凭据仅落 outbox，管理员/HTTP 调用方不可读；生产需替换投递适配器。 |
| B1-R03（审批消费侧） | **关闭（有保留）** | 已修：迁移 `0003:33-35` 增加 `consumed_at/consumed_by`；`validate_approval`/`validate_setting_approval` 校验 `resource/state/object_id/action/source_version/applicant/decided_by≠申请人` 与复核人在职有权，`SELECT ... FOR UPDATE` + `UPDATE ... WHERE consumed_at IS NULL` 一次性消费（`service.rs:1353-1480`、`settings/service.rs:494-608`）；所有调用点传入真实对象/动作/版本（`org.rs:525-535/2442-2472/2635-2668`、`settings/service.rs:843-865/939-965`）；测试覆盖无审批/伪造/未通过/自审/无权复核/重复使用/跨对象复用/版本不符/参数审批一次性（`b1_integration.rs:1507-1703`、`2335-2459`、`3256-3378`），夹具已用 `fixture_approval` 标注且 `TECH.md:190` 声明创建/决定接口留 B4。并发保护：行锁 + 条件更新可防并发重复消费（测试为顺序复用，未单独并发压测）；保留：复核人范围校验缺口见 B1-R12；无审批创建/决定 API 属特批 B4 边界。 |
| B1-R04（org_admin 收敛） | **关闭** | 已修：`check_rule_grant` 删除 full_admin 短路，allow/deny 均要求调用人自身有效 allow 规则覆盖资源/动作/数据范围（`service.rs:1636-1679`）；`caller_can_grant_role` 逐项校验目标角色规则/范围/字段覆盖（`:1514-1585`）；`create_rule` 对通配、`iam_member`/`sys_audit`、显式禁止、字段 full 强制审批（`org.rs:2631-2669`）；整改迁移移除 org_admin 通配与 `iam_member/sys_audit/portal`；测试验证纯 org_admin 读成员/审计 403、org_admin 重建 `iam_member/sys_audit`（含 deny）被 422 拒绝且数据库无新规则（`b1_integration.rs:1411-1470`、`1534-1573`）。 |
| B1-R05（审计范围） | **关闭（有保留）** | 已修：`SCOPE_PREDICATE` 实体改为 `entity_id = $7 OR (entity_id IS NULL AND account_id = $9)`，不再整体放行空实体（`db/audit.rs:218-222`）；`logout`、`revoke_session`、`complete_password`、登录失败/成功均写站点/主体/客户范围（`auth.rs:285-333/385-410/573/630/803/855-862/926-927`、`org.rs:1739-1745/1790-1814`）；测试断言 logout/session.revoke/password.complete/登录失败审计带实体，无主体且非本人的审计行对审计员不可见（`b1_integration.rs:987-996`、`1220-1351`、`2129-2185`）。保留：未知账号登录（account_id 为空）与客户事件（entity_id 为空）不满足 `account_id=$9`，对审计员不可见——属可见性不足而非越权泄露，见 B1-R14。 |
| B1-R06（客户隔离/auditor 收敛） | **关闭（有保留）** | 已修：迁移 `0003:41-43` 删除 auditor 的 `iam_member` 规则，回退脚本可恢复且回退演练验证恢复 2 条、重新迁移后归零（`b1_integration.rs:4258-4338`）；`isolation_ok` 员工分支对 `target.customer_id` 要求 `allowed_customer_ids` 包含（`authz.rs:259-265`）；测试验证审计员 `access_check iam_member` 为 false、成员列表被拒（`:2188-2220`）。保留：员工侧 `allowed_customer_ids` 从未填充（仅客户分支赋值，`auth.rs:1153-1157/1269-1273/1206/1318`），导致任何员工对客户归属对象的访问一律拒绝（含显式客户范围规则），属过度收紧的功能限制，见 B1-R13。 |
| B1-R07（脱敏/契约/轮换） | **关闭（有保留）** | 已修：`create_site/update_site/branding` 审计经 `redacted_for_audit` 脱敏 contacts/seo/branding（`service.rs:136-140/797-804/870-888/930-931`）；`apply_field_modes` 递归覆盖 `legal_no/billing/bank_account/card_no/id_card/id_number/tax_no` 及内嵌对象（`authz.rs:465-545`）；创建类响应补 `row_version`（`handlers/iam.rs:76-79/193-196/246-249/441-444/534-537/588-591/1072-1075/1117-1120/1243-1246`、`handlers/sites.rs:59-62`、`handlers/settings.rs:105-108/242-245/448/494/559/612-615`），`ApiOk` 输出 `ETag`（`error.rs:15-31`）；`verify_mfa`/`logout` 与 `start_write` 同事务（`handlers/auth.rs:138-188/200-224`）；`switch_context` 撤销旧会话并签发新会话（`service.rs:1186-1246`），测试断言旧令牌 401、新令牌 200、Cookie 含 Secure（`b1_integration.rs:1982-2016`）。残余：① 切换空间响应体仍含新 `session_token`（B1-R11）；② 跨站一次性码兑换未实现（G08，见 B1-R15）；③ `redact_json` 敏感键清单未含 `legal_no/billing`（当前实体审计未写这两字段，见 B1-R16）；④ `switch_context` 幂等重放不可达（旧令牌已撤销）且响应无 `row_version`。 |
| B1-R08（创建响应/事务/切换） | **关闭（见 R07 残余）** | 创建类响应已补 `row_version` 并输出 ETag；`verify_mfa`/`logout` 已合并事务；`switch_context` 已轮换会话并撤销旧令牌；`me_view` 已对任意范围有效禁止规则剔除权限点（`service.rs:1692-1699`）。保留 B1-R11/R15。 |
| B1-R09（文档虚报） | **关闭** | `TECH.md` §9 已改为 16 单元 + 8 集成 = 24 项并列出实际用例名（`:163-172`），§10 已更新 MFA 带外投递、审批 B4 边界、字段脱敏与重放视图（`:184-195`）；追踪矩阵旧用例名已清除（检索 `it_09_02_dept_employee_state_and_audit`/`it_09_04_state_guards`/`it_15_02_settings_dict_calendar_site_worker` 无命中）；`TECH.md` 与追踪矩阵无“23 项/7 集成/多因素未实现”残留。保留：`TECH.md:194` 称主体 `legal_no/billing` 审计脱敏，但 `redact_json` 键表未含二者（当前审计未写该字段），见 B1-R16。 |
| B1-R10（状态机副作用/并发/证据/me_view） | **关闭** | SM0905 休假写入 `on_duty=false/accepts_lead=false`、返岗重算接单资格（`org.rs:1102-1149`）；参数预览使用 `pg_advisory_xact_lock`（`settings/service.rs:660`）；证据校验要求 `sys_file.status='ready' AND owner_id=操作人`（`settings/service.rs:610-630`）；`me_view` 禁止规则不再限 `AllAuthorized`；测试覆盖 SM0905 分配池、预览并发锁/证据归属、me_view（`b1_integration.rs` 对应用例，CI 24 项通过）。 |

### 10.3 首轮 16 条回归结果

| 原编号 | 当前状态 | 依据 |
|---|---|---|
| B1-QA-01 | **已关闭** | 见 B1-R02；`proof` 契约/attempts/带外投递完成；管理员响应无 proof。 |
| B1-QA-02 | **已关闭** | 见 B1-R01；未完成 MFA 不建会话、不下发 Cookie、`mfa_verified` 强制校验。 |
| B1-QA-03 | **已关闭** | 任职有效期/绑定窗口/可授范围校验保持；无回归。 |
| B1-QA-04 | **已关闭** | contexts 过滤、审计范围/404、org_admin 收敛、auditor 收敛均保持；新发现见 B1-R13/R14。 |
| B1-QA-05 | **已关闭（消费侧）** | 审批绑定与一次性消费已实现；复核人范围缺口见 B1-R12。 |
| B1-QA-06 | **已关闭** | 响应/重放/审计脱敏与 `legal_no/billing` 字段策略已实现并测试；键表潜在缺口见 B1-R16。 |
| B1-QA-07 | **已关闭** | CSRF/ETag/幂等/If-Match/错误码保持；创建类 ETag 已补；事务合并与切换轮换已实现；残余见 B1-R11/R15。 |
| B1-QA-08 | **已关闭** | 状态机幂等动作码无回归。 |
| B1-QA-09 | **已关闭** | SM0905/0909/1505 与 A07 无回归，A02/A03 副作用已补。 |
| B1-QA-10 | **已关闭** | 审计同事务、拒绝留痕、摘要/脱敏、TRUNCATE 触发器无回归；可见性缺口见 B1-R14。 |
| B1-QA-11 | **已关闭** | 凭据尝试次数与失败幂等提交无回归。 |
| B1-QA-12 | **已关闭** | G28/API-09-088 客户本人展示资料无回归。 |
| B1-QA-13 | **已关闭** | TECH/追踪矩阵已同步实际 24 项与边界；无旧用例名/虚报残留。 |
| B1-QA-14 | **已关闭** | 参数登记/预览/审批/Worker/日历/档案无回归，预览锁与证据归属已补。 |
| B1-QA-15 | **已关闭** | 24 项实测、独立隔离库、无静默跳过/弱断言；无 `#[ignore]`。 |
| B1-QA-16 | **已关闭** | 列表全量鉴权、账号分离权限面、TRUNCATE 触发器、0003/0002 回退演练均通过。 |

### 10.4 残余阻断与影响

| 编号 | 等级 | 位置 | 问题与影响 |
|---|---|---|---|
| B1-R11 | 阻断 | `crates/iam/src/service.rs:1238-1246`；`apps/api/src/handlers/iam.rs:1477-1497`；`b1_integration.rs:1982-2001` | `POST /portal/context` 响应 `data` 原样包含新 `session_token`（同时经 Cookie 下发）。会话凭据进入响应体，前端 JS/浏览器插件/XSS 可读取，破坏 HttpOnly 边界；API-09-018 响应仅定义 `customer_id/site_id`。测试只断言 Cookie 轮换与旧令牌失效，未断言响应体不含令牌。 |
| B1-R12 | 高 | `crates/iam/src/service.rs:1433-1461`；`crates/settings/src/service.rs:569-593` | 审批复核人授权查询仅校验 `resource/action`、账号 active，不校验复核人规则的数据范围（主体/站点/客户/部门）、绑定 `assignment_id` 任职有效期与员工状态。仅具实体 E1 复核权限的账号可复核 E2 目标，或任职已结束的复核人仍可复核，偏离“另一名有权限人员复核”的逐对象口径。测试仅覆盖无权限普通员工复核，未覆盖受限范围复核人。 |
| B1-R13 | 中 | `crates/iam/src/auth.rs:1153-1157`、`1269-1273`；`crates/core/src/authz.rs:259-265` | 员工 `Principal.allowed_customer_ids` 从未填充（仅客户分支赋值），导致任何员工（含显式授予客户范围规则）对 `iam_member` 等客户归属对象的访问一律被拒；属过度收紧的功能限制，B2/B4 客户成员管理需修正。 |
| B1-R14 | 中 | `crates/db/src/audit.rs:218-222`；`crates/iam/src/auth.rs:187-201`；`b1_integration.rs:1364-1371` | 未知账号登录失败（`account_id=NULL`）与客户事件（`entity_id=NULL`、`account_id=客户`）不满足审计谓词 `account_id=$9`，对审计员不可见；测试仅用 SQL 统计未知账号 deny 行，未通过审计 API 验证。属审计可见性不足，不构成越权泄露。 |
| B1-R15 | 中 | `crates/iam/src/service.rs:1147-1166`；`docs/requirements/专项操作权限与状态机矩阵-V1.0.md:153` | `switch_context` 会话绑定站点时只能沿用原站点，跨站切换仍依赖重新登录；未实现 G08“跨站通过一次性码兑换”。同时切换后无 `row_version`/ETag，幂等重放因旧令牌已撤销不可达（客户端丢响应需重新登录）。 |
| B1-R16 | 低 | `crates/core/src/redact.rs:8-32`；`crates/iam/src/service.rs:136-140`；`crates/settings/src/service.rs:145-152` | `redact_json` 敏感键表未含 `legal_no/billing`，`redacted_for_audit` 依赖该表；当前实体创建/流转审计未写这两字段故未实际泄露，但 `TECH.md:194` 的“主体 legal_no/billing 审计脱敏”声明缺少直接实现，后续新增实体审计字段时存在回归风险。另 `sys_delivery_outbox` 明文落盘且默认适配器不实际发送，属已声明的本地/CI 边界，生产部署前必须替换适配器并制定 outbox 清理/保护策略。 |

### 10.5 是否可转「已验收」的依据

**当前不建议直接转「已验收」，维持「待验收」；在关闭 B1-R11、B1-R12 后可由负责人决定转「已验收」。** 依据：

1. 首轮 16 条与第二轮 B1-R01~R10 的核心阻断均已逐项验证关闭；CI 两轮 success、24 项真实测试通过、迁移 0003 追加与 0003/0002 回退演练可复现、文档与追踪矩阵已同步。
2. 但 B1-R11 使轮换后的会话令牌进入响应体（安全边界回退），B1-R12 使受限复核人可跨范围复核（授权口径缺口）；二者均属安全/授权实质问题，不宜以“有条件”直接放行。
3. 建议整改最小范围：`switch_context` 从响应 `data` 移除 `session_token`（仅保留 Cookie 下发；`csrf_token` 可保留或按契约处理），并补“响应体不含会话令牌”测试；`validate_approval`/`validate_setting_approval` 的复核人查询复用 `load_rules_in` 或补充规则范围/主体/站点/客户/任职有效期校验，并补“受限范围复核人被拒”测试。
4. B1-R13~R16 可在 B2/B4 或部署前处理，但应在 `TECH.md` 与进度台账登记为已知边界/待办；其中 R13 影响后续客户成员管理，R14 影响审计可见性，R15 影响跨站切换，R16 属潜在回归风险。
5. 上述两项修复后推送并触发新 CI，05 复验 R11/R12 关闭且无回归，即可提交“可转已验收”的依据；当前结论为**有条件通过（暂不转已验收）**。

### 10.6 未测项与限制

1. 本地无 PostgreSQL/Docker/`cc`，未本地复跑 24 项测试与回退演练；实测证据来自 CI 真实 PostgreSQL 18 日志（已核对提交哈希、日志与用例名）。
2. 审批一次性消费的并发保护经源码核对（`FOR UPDATE` + 条件 `UPDATE`），未单独做双连接并发消费测试；复核人范围缺口、`switch_context` 响应体令牌、allowed_customer_ids 空值、审计可见性缺口为静态确认。
3. 未做动态渗透、XSS 验证、性能压测、备份恢复与离线安装演练；未对全部 88/135 接口逐项验收。
4. 未核查 GitHub 分支保护/必需审批人等仓库设置；仅核对 refs、tag 与 CI 运行状态。

### 10.7 证据命令摘要

```text
# 提交与分支
$ git log --oneline -5 origin/b1/platform
# da2262d B1: 进度台账回写为待验收（第三轮整改 d735439，CI 51568634249，待 05 复验）
# d735439 B1 第三轮整改：按特批边界修复 B1-R01~R10（QUALITY.md §9.3）
# 0bca251 B1: 第二轮复验记录（部分关闭，残余阻断 B1-R01~R10）
$ git merge-base --is-ancestor origin/main HEAD && echo ok   # ok；origin/main=d8f85aa
$ git ls-remote --tags origin                                # 空

# CI（两轮均 success，真实 postgres:18）
$ gh run view 51568634249 --json headSha,headBranch,conclusion,event
# headSha=d735439e710c50e82cf6949df0c57121d79c1c2c, headBranch=b1/platform, conclusion=success, event=push
$ gh run view 51568942530 --json headSha,headBranch,conclusion,event
# headSha=da2262d130661678563ba65978333ed8d37b048b, headBranch=b1/platform, conclusion=success, event=push
# 日志：docker pull postgres:18 / migrations applied ×2
#       migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0 / account separation ok
#       test result: 8 passed（集成）；13 passed（core）；2 passed（iam）；1 passed（settings）
#       合计 24 passed / 0 failed / 0 ignored

# 文档与基线（本地）
$ python3 scripts/ci/check_docs.py   # 通过
$ (cd docs/requirements && sha256sum -c SHA256SUMS.txt)   # 13/13 OK
```

---

## 11 B1 平台底座第四轮复验记录（整改提交 89e8696 / 台账 47b9579）

> 复验日期：2026-12-24（北京时间）
> 复验人：05 独立质量与安全
> 复验对象：`b1/platform` 提交 `89e8696`（R11/R12 整改与边界登记）与 `47b9579`（台账），父提交 `875ef0e`（第三轮复验记录）；`origin/main=d8f85aa` 未变，未合并 `main`、无 tag。
> 依据：`docs/requirements/` 13 份 V1.0 文档、`AGENTS.md`、`docs/QUALITY.md` §10.4 的 B1-R11/R12 与 §10.5 复验条件、负责人批准边界（只修 R11/R12，R13–R16 与投递边界登记）。
> 方式：只读复核 `git diff 875ef0e..89e8696`、当前源码/测试/文档、CI 运行与日志；本地执行文档/基线校验。未修改实现代码，仅追加本记录并单独提交。
> 环境：同 §8–§10；本地仍无 PostgreSQL/Docker/`cc`，测试实测证据来自 GitHub Actions 真实 PostgreSQL 18 日志。

### 11.1 结论

**通过（复验通过；建议负责人可将 B1 转「已验收」）。** B1-R11、B1-R12 均已真正关闭，回归无影响，边界登记与代码现状一致；仅余 2 项非阻断测试/边界细节建议后续批次补强。

- **B1-R11 关闭**：`switch_context` 返回值改为 `(data, token)`，`data` 仅含 `customer_id/site_id`（`crates/iam/src/service.rs:1116-1264`），令牌只经 `HttpOnly; Secure; SameSite=Lax` Cookie 下发（`apps/api/src/handlers/iam.rs:1465-1492`）；测试断言响应 `data` 恰为 2 个字段、不含 `session_token/csrf_token/session_id/member_id/expires_at`、不含新旧令牌，旧令牌 401、新 Cookie 可访问 `/auth/me`（`apps/api/tests/b1_integration.rs:1982-2035`）。
- **B1-R12 关闭**：新增 `reviewer_can_review`（`crates/iam/src/service.rs:1463-1513`）复用 `principal_for_account_in` + `load_rules_in` + `evaluate`，校验复核人启用员工域账号、员工 `active/leave`、绑定与关联任职有效期，并按目标对象（主体/站点/客户/部门）范围与显式禁止优先判定；`validate_approval` 与 `validate_setting_approval` 均改用统一校验（`service.rs:1530-1620`、`settings/service.rs:491-615`）；岗位角色配置传部门目标（`org.rs:525-535`），参数审批按作用域构造目标；`scope_filters_ok` 补 `dept_ids` 过滤（`crates/core/src/authz.rs:289-292`）。
- **负向/正控测试**：规则审批受限范围复核人被拒且不消费审批单、无范围限制复核人正控（`b1_integration.rs:2490-2587`）；复核人绑定任职过期被拒（`:2588-2670`）；参数审批受限站点复核人被拒且不消费、正控（`:3610-3700`）。CI 实测 8 集成 + 16 单元 = 24 项通过。
- **边界登记**：`docs/TECH.md` §10.1 与 `docs/PROGRESS.md`「已知边界」已登记 B1-R13~R16 与 outbox 明文落盘/默认适配器不实际发送的部署前替换要求，内容与当前代码一致，无误导。

### 11.2 B1-R11 / B1-R12 逐条结果

| 编号 | 结果 | 核对证据 |
|---|---|---|
| B1-R11（切换空间响应体令牌） | **关闭** | `switch_context` 响应体仅 `customer_id/site_id`；新令牌只经 `with_cookie` 下发，旧会话已撤销；测试校验 `data` 字段数=2、禁止字段列表、正文不含新旧令牌，并验证旧令牌 401/新 Cookie 200；`TECH.md:196` 已声明。 |
| B1-R12（复核人范围/任职校验） | **关闭** | `reviewer_can_review` 统一校验账号/员工状态、绑定与任职有效期（`load_rules_in`）、规则数据范围（`evaluate` + `scope_filters_ok`）；规则、绑定、参数三类审批均走该函数；测试覆盖受限主体复核人、任职过期复核人、受限站点复核人被拒且不消费审批单，及无范围限制复核人正控；`TECH.md:190` 已同步口径。 |

### 11.3 回归确认

| 项 | 结果 | 证据 |
|---|---|---|
| 此前通过项（首轮 16 条 / 二轮 R01–R10 / 三轮 R11–R16 判定） | **无回归** | 24 项测试全过（`8 passed` 集成、`13 passed` core、`2 passed` iam、`1 passed` settings，`0 failed/0 ignored`）；无 `#[ignore]`、无 `||` 弱断言、无静默跳过；`switch_context` 旧令牌失效/新 Cookie 可用、MFA/激活/重置、审批一次性消费、审计范围、字段脱敏、ETag、迁移分离/回退演练均保持通过。 |
| CI 与提交一致性 | **通过** | `gh run view 51578017346`：`headSha=89e8696b2d9270baf6a063ae4175d6dd7e5d94a9`、`headBranch=b1/platform`、`conclusion=success`、`event=push`；`gh run view 51578382876`：`headSha=47b9579815bec5bc4c5522f97043aa472f22e842`、`success`；日志显示真实 `postgres:18` 启动、`migrations applied` 两次、`migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`、`account separation ok`。 |
| 迁移与回退 | **通过** | 本轮无新增迁移（仍为 0001/0002/0003）；`it_15_04` 回退演练（0003→0002→重新迁移）保持通过；`check-separation` 权限面校验通过。 |
| 文档与基线 | **通过** | 本地 `python3 scripts/ci/check_docs.py` 通过；`sha256sum -c SHA256SUMS.txt` 13/13 OK；`TECH.md`/追踪矩阵无旧用例名与虚报；仅 `docs/QUALITY.md` 有本次改动。 |
| 边界登记一致性 | **一致** | 逐项核对：R13 员工 `allowed_customer_ids` 未填充（`auth.rs:1153-1157/1269-1273`）→ 已登记；R14 未知账号/客户事件审计不可见（`db/audit.rs:218-222`、`auth.rs:187-201`）→ 已登记；R15 跨站一次性码未实现、切换响应无 `row_version`、重放不可达（`service.rs:1116-1264`）→ 已登记；R16 `redact_json` 未含 `legal_no/billing` 且当前实体审计未写该字段（`core/redact.rs:8-32`、`settings/service.rs:145-152`）→ 已登记；outbox 明文落盘与默认适配器仅落库不发送（`iam/delivery.rs:34-64`、`state.rs:22`）→ 已登记部署前替换要求。`TECH.md` §10.1 与 `PROGRESS.md` 表格内容一致，无夸大或误导。 |

### 11.4 残余非阻断项（建议后续批次补强）

| 编号 | 等级 | 说明 |
|---|---|---|
| B1-R17 | 低（测试缺口） | 提交说明称“规则、绑定、参数三类审批各补受限复核人被拒负向测试”；实际新增用例为规则审批（受限主体 + 任职过期）与参数审批（受限站点），绑定类审批未单列受限复核人负向用例。因三类审批共用 `reviewer_can_review` 且规则/参数负向已覆盖，判为非阻断；建议 B4 补一条绑定审批受限复核人被拒用例。 |
| B1-R18 | 低（边界语义） | `scope_filters_ok` 新增 `dept_ids` 过滤按目标 `dept_id` 精确匹配（`authz.rs:289-292`）；若后续存在 `scope_kind=dept_and_children` 且显式填写 `dept_ids` 的规则，子部门目标会被拒（当前 B1 规则用法与测试未触发）。建议 B2 明确“`dept_ids` 与 `dept_and_children` 组合”语义并补单测。 |
| B1-R13~R16 / 投递边界 | 已登记 | 维持 `TECH.md` §10.1 与 `PROGRESS.md` 登记：R13/R14 待 B2/B4；R15 待 B2 站点/门户能力；R16 待 B2 补键表；outbox 部署前必须替换真实带外投递适配器并制定访问控制/保留期/清理策略。 |

### 11.5 是否可转「已验收」的依据

**可以转「已验收」。** 依据：

1. 第三轮遗留的两项阻断 B1-R11、B1-R12 已按要求关闭，并有对应负向/正控测试与 CI 实测证据；未发现新的安全/授权/审计阻断。
2. 首轮 16 条、第二轮 R01–R10 与第三轮已关闭项回归通过；CI 两轮 success、24 项测试全过、真实 PostgreSQL 18、迁移两次幂等与账号分离/回退演练均通过。
3. `TECH.md` §10.1 与 `PROGRESS.md` 已如实登记 R13–R16 与投递边界，内容与代码现状一致，未将未实现项写成已完成。
4. 建议由负责人将 `docs/PROGRESS.md` 中 B1 状态由「待验收」转「已验收」；B1-R13~R16 与 outbox 替换要求作为已登记边界在 B2/B4 及部署前跟踪，不阻断本次验收。

### 11.6 未测项与限制

1. 本地无 PostgreSQL/Docker/`cc`，未本地复跑 24 项测试；实测证据来自 CI 真实 PostgreSQL 18 日志（已核对提交哈希、日志与用例名）。
2. 未做动态渗透、性能压测、备份恢复与离线安装演练；未对全部 88/135 接口逐项验收。
3. B1-R17（绑定审批受限复核人测试缺口）与 B1-R18（`dept_ids` 与 `dept_and_children` 组合语义）为静态核对确认的非阻断项。

### 11.7 证据命令摘要

```text
# 提交与分支
$ git log --oneline -5 origin/b1/platform
# 47b9579 B1: 进度台账回写为待验收（第四轮整改 89e8696，CI 51578017346，待 05 复验）
# 89e8696 B1 第四轮整改：修复 B1-R11/R12 并登记 R13–R16 与投递边界
# 875ef0e B1: 第三轮复验记录（有条件通过，残余 B1-R11~R16）
$ git merge-base --is-ancestor origin/main HEAD && echo ok   # ok；origin/main=d8f85aa
$ git ls-remote --tags origin                                # 空

# CI（两轮均 success，真实 postgres:18）
$ gh run view 51578017346 --json headSha,headBranch,conclusion,event
# headSha=89e8696b2d9270baf6a063ae4175d6dd7e5d94a9, headBranch=b1/platform, conclusion=success, event=push
$ gh run view 51578382876 --json headSha,headBranch,conclusion,event
# headSha=47b9579815bec5bc4c5522f97043aa472f22e842, headBranch=b1/platform, conclusion=success, event=push
# 日志：docker pull postgres:18 / migrations applied ×2
#       migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0 / account separation ok
#       test result: 8 passed（集成）；13 passed（core）；2 passed（iam）；1 passed（settings）
#       合计 24 passed / 0 failed / 0 ignored

# 文档与基线（本地）
$ python3 scripts/ci/check_docs.py   # 通过
$ (cd docs/requirements && sha256sum -c SHA256SUMS.txt)   # 13/13 OK
```

---

## 12 B1 前后端修复与前端适配独立验收（后端 4f996ef / 文档 7de9fc3 / 前端 8fea3a0 / 台账 f5e95f8）

> 验收日期：2026-12-24（北京时间）
> 验收人：05 独立质量与安全
> 验收对象：`b1/platform` 分支；后端四项修复 `4f996ef`（文档 `7de9fc3`，CI `51591889012`）；前端适配 `8fea3a0`（台账 `f5e95f8`，CI `51594957812`、`51595339603`）；父提交 `86ae85f`（第四轮后端复验记录）。`origin/main=d8f85aa` 未变，未合并 `main`、无 tag。
> 依据：`docs/requirements/` 13 份 V1.0 文档、`AGENTS.md`、`docs/TECH.md` §10.2/§10.3/§11.4、`docs/PROGRESS.md`、负责人批准方案 A（本轮仅修 B1-FE-01/02/04/06；B1-FE-03、B1-FE-05、B1-R13–R16、outbox 适配器范围外只登记）。
> 方式：只读复核代码/测试/迁移/文档；核对 CI 运行与日志；读取本地共享证据 `/home/trae/b1-frontend-evidence/`（`e2e-results.json`、`run-e2e.mjs`、`seed.mjs`、35 张截图）；本地执行文档/基线校验。未修改实现代码，仅追加本记录并单独提交。
> 环境：同 §8–§11；本地无 PostgreSQL/Docker/`cc`，后端实测以 CI 真实 PostgreSQL 18 日志为准；前端 50/50 以 04 提供的真实浏览器证据与脚本核对为准。

### 12.1 结论

**有条件通过（代码与功能回归通过；文档存在 2 处需更正的失实表述，更正后方可转「已验收」）。**

- **后端四项修复全部通过**：B1-FE-01 死锁消除（`svc_try!` 全部 44 处先回滚再写拒绝审计，超时断言与真实浏览器 409 证据一致）；B1-FE-02 CSRF 三来源恢复与 Cookie 一致（`GET /auth/csrf`、`auth/me.csrf`、切换响应头 `X-CSRF-Token`；错误值 403、无会话 401、响应体仍不带令牌）；B1-FE-04 日历例外映射到 `sys_calendar.list_day/read_day`，写入后列表/详情可读；B1-FE-06 岗位默认角色映射到 `org_position.config_roles` 并补 `API-09-058`，回读与权限目录正常；越权路径仍由服务端鉴权拒绝。
- **前端适配通过**：全部写请求统一经 `apiRequest` 携带 `Idempotency-Key` 与 `If-Match`；CSRF 只驻内存；零 Bearer；掩码渲染；路由权限守卫与菜单/按钮裁剪；`e2e-results.json` 为 50/50、`simulatedHttpResponses: 0`，脚本无 HTTP mock，outbox 取凭据与审批 SQL 夹具已如实标注；35 张截图与 JSON 在 `/home/trae/b1-frontend-evidence/` 可核验。
- **范围外边界如实登记**：B1-FE-03、B1-FE-05 仍登记未关闭；R13–R16 与 outbox 投递边界保持 §10.1 原结论；未发现范围外代码改动。
- **需更正的文档失实（非代码阻断）**：① `docs/TECH.md:312` 与 `docs/PROGRESS.md:19` 写“Rust 测试累计 **252** 通过/252 项测试全过”，CI 日志实测为 **24 项**（8 集成 + 16 单元），属明显数字错误；② `TECH.md:322` 与 `PROGRESS.md:19` 称截图/JSON 保存在“工作区 `artifacts/b1-frontend/` 并同步 `/home/trae/b1-frontend-evidence/`”，当前仓库工作区无该目录（脚本实际写入另一工作区路径 `/workspace/hope_rust_traeteam_1220-kuwh7zqb/artifacts/b1-frontend`），可核验证据为 `/home/trae/b1-frontend-evidence/`（35 张截图 + JSON + 脚本）。另 `e2e-results.json` 的 `simulatedHttpResponses: 0` 为脚本硬编码常量（非自动计数），但脚本未发现 `page.route/fulfill` 等 API mock，结论与证据不矛盾。

### 12.2 重点核验结果

| # | 核验项 | 结果 | 证据与说明 |
|---|---|---|---|
| 1 | 死锁消除（svc_try! 回滚顺序、44 处、超时/并发） | **通过** | `apps/api/src/handlers/mod.rs:229-253` 宏签名增加 `$tx`，Err 分支先 `$tx.rollback().await` 再调用 `record_rejection`（独立连接写 `sys_audit`）；全仓 `svc_try!` 调用点 **44 处**（`iam.rs` 28、`settings.rs` 12、`sites.rs` 4）全部传入 `tx`，编译与测试通过；`record_rejection` 仅由该宏调用，无其他持锁写审计路径。`b1_integration.rs` `it_09_03` 新增 5 秒 `tokio::time::timeout`：最后管理员自停用返回 409 `09_027_LAST_ADMIN`，随后同账号登录 200，均未超时；04 真实浏览器实测 392ms 返回 409、`afterMe=200`、拒绝审计落库。说明：为超时断言+真实浏览器实测，非双连接并发压测，但已覆盖原自锁/残留锁场景。 |
| 2 | CSRF（GET /auth/csrf、me.csrf、切换头、Cookie 一致；403/401；R11 不回退） | **通过** | `routes.rs` 注册 `GET /api/v1/auth/csrf`；`handlers/auth.rs:227-263` 校验有效会话，返回 `data.csrf`/`data.expires_at`、`Cache-Control: no-store`，无/无效会话 401 `09_032_SESSION`；`me` 返回同源 `data.csrf`（`:265-282`）；`switch_context` 响应头 `X-CSRF-Token` 等于 `csrf_token_for(新令牌)` 且 `no-store`，响应体仍仅 `customer_id/site_id`（`handlers/iam.rs:1515-1526`，保持 B1-R11）。中间件 Cookie 写操作校验 `X-CSRF-Token`，错误值 403 `CSRF_FAILED`（`middleware.rs:53-77`）；测试覆盖 `it_09_01`（取回/me 一致、匿名/无效 401、错误 CSRF 403、正确 CSRF 写 200）与 `it_09_02`（切换后旧 CSRF 403、新 CSRF 200、旧令牌 401）。 |
| 3 | 日历例外/岗位角色资源映射、读写与越权 | **通过（有保留）** | `map_resource`：`sys-calendar-day` → `("sys_calendar_day","list_day","read_day")`，`org-position-role` → `("org_position_role","config_roles","config_roles")`（`handlers/records.rs:29-30/43`）；`authz_resource_for` 将前者鉴权资源归 `sys_calendar`、后者归 `org_position`（`service.rs:676-682`），`list_records`/`get_record` 均用映射后资源与动作（`:684-766`）；权限目录 API-15-074/104（`sys_calendar.list_day/read_day`）与 API-09-058（`org_position.config_roles`）已存在（`permissions.rs:270-277/506/548`）；`load_target("org_position_role")` 由 `dept_id` 推导部门子树/主体（`service.rs:515-533`），`sys_calendar_day` 走存在性校验与主资源鉴权。测试 `it_15_03` 验证例外写入 200 后列表含该行、详情 200；`it_09_03` 验证 `org-position-role` 列表回读与 `auth/me` 含 `API-09-058`。保留：未为这两个资源单列“普通员工/受限范围越权 403”负向用例，但 `list_records` 的 `has_any` 与 `evaluate` 仍按资源/动作/范围强制鉴权，代码路径无放行；建议后续补负向断言。 |
| 4 | 前端（写请求幂等/版本、CSRF 内存、零 Bearer、掩码、无越权直访；50/50 与夹具标注） | **通过** | 前端唯一网络出口 `apps/admin-web/src/lib/http.ts` 对全部写方法统一加 `Idempotency-Key` 与 `If-Match`（`:173-195`）；全仓 `fetch` 仅此一处，`api.ts` 48 处均经 `apiRequest`；CSRF 仅存 Pinia 内存（`session.ts:13-14`），无 `localStorage/sessionStorage/document.cookie` 写入（源码检索与单测）；无 `Authorization`/`Bearer`（源码检索与 e2e `globalInvariants.bearerRequests=[]`）；`MaskedText`/`maskSensitiveParamValue` 掩码渲染；路由 `beforeEach` 校验 `meta.permission`（`router/index.ts:143-175`），菜单/按钮按权限裁剪，e2e 覆盖审计员权限隐藏（第 44/45 项）与零权限账号进入 403（第 14 项）。证据：`/home/trae/b1-frontend-evidence/e2e-results.json` 为 `total=50, pass=50, fail=0, simulatedHttpResponses=0`，`globalInvariants` 四数组均为空；`run-e2e.mjs` 未使用 `page.route/fulfill` 等 API mock，第 556 行 SQL 审批夹具与第 29 行 outbox 取凭据均有明确注释，JSON `note` 与 `TECH.md:322` 如实标注“夹具/outbox 模拟带外渠道，不代表审批模块或短信邮件通道已验收”；35 张截图齐全。保留：`simulatedHttpResponses: 0` 为脚本常量（无自动计数），且未单列“受限账号直接输入 URL 访问受限路由”的 e2e 项（路由守卫已实现，服务端仍逐对象鉴权）。 |
| 5 | 回归、文档与范围外登记 | **有条件通过** | 回归：CI `51591889012`、`51594957812`、`51595339603` 四任务全 `success`；Rust 实测 8 集成 + 13 core + 2 iam + 1 settings = 24 项通过、0 失败/0 忽略；Node 9 测试文件 58 项通过、typecheck/vite build 通过；前 15 页面由 50 项 e2e 覆盖（13 个后台路由 + 登录/激活）。范围外：B1-FE-03（logout 不清 Cookie）、B1-FE-05（主体隔离，PROGRESS B1-FE-B03 待 02 结论）、R13–R16、outbox 边界均如实登记且本轮未改代码。文档问题：`TECH.md:312`/`PROGRESS.md:19` 的“252 项测试”与实际 24 项不符；`TECH.md:322`/`PROGRESS.md:19` 的“工作区 artifacts/b1-frontend/”路径在当前工作区不存在，证据实际在 `/home/trae/b1-frontend-evidence/`。 |

### 12.3 残余问题与影响

| 编号 | 等级 | 位置 | 说明 |
|---|---|---|---|
| B1-ACC-01 | 中（文档失实） | `docs/TECH.md:312`；`docs/PROGRESS.md:19` | 写“Rust 测试累计 252 通过 / 252 项测试全过”，CI 日志实测为 24 项（8 集成 + 16 单元）。属验收证据数字错误，需更正为 24（或说明 252 的统计口径并附证据），否则构成虚报。 |
| B1-ACC-02 | 低（证据路径） | `docs/TECH.md:322`；`docs/PROGRESS.md:19` | 称 35 张截图与 JSON 保存在“工作区 `artifacts/b1-frontend/`”，当前仓库工作区无该目录（`artifacts/` 被 `.gitignore` 忽略，脚本实际写入另一工作区 `/workspace/hope_rust_traeteam_1220-kuwh7zqb/artifacts/b1-frontend`）；可核验证据为 `/home/trae/b1-frontend-evidence/`（35 张截图 + `e2e-results.json` + 脚本）。建议修正路径表述。 |
| B1-ACC-03 | 低（测试缺口） | `apps/api/tests/b1_integration.rs`；`run-e2e.mjs` | 新增日历例外/岗位角色两个资源未单列越权 403 负向集成用例（代码鉴权路径正确）；e2e 未单列受限账号直接输入受限 URL 的 403 项；`simulatedHttpResponses: 0` 为常量而非自动计数。均为非阻断，建议后续补强。 |

### 12.4 是否可转「已验收」的依据

**完成 B1-ACC-01/02 文档更正后，可转「已验收」；当前为有条件通过，建议先更正再转。** 依据：

1. 后端四项修复（B1-FE-01/02/04/06）经代码、集成测试（24 项）与 CI 真实 PostgreSQL 18 验证通过，未发现新的安全/授权/审计阻断；CSRF 与 B1-R11 契约未回退。
2. 前端适配与 50/50 真实浏览器证据一致（`simulatedHttpResponses: 0`，脚本无 API mock；outbox/SQL 夹具已如实标注），写请求幂等/版本、CSRF 内存、零 Bearer、掩码与权限守卫均有代码与证据支撑；前 15 页面无回归。
3. 范围外 B1-FE-03/05、R13–R16、outbox 边界如实登记且未改动，不因未修判阻断。
4. 唯一需先处理的是文档失实：将 `TECH.md:312` 与 `PROGRESS.md:19` 的“252 项测试”更正为 24 项（并同步证据口径），修正“工作区 artifacts/b1-frontend/”路径表述为实际可核验位置（或补入可访问证据）；更正后由负责人将 B1 前端与后端修复行由「待验收」转「已验收」，B1 批次整体再按计划收口。

### 12.5 未测项与限制

1. 本地无 PostgreSQL/Docker/`cc`，未本地复跑 24 项 Rust 测试与 50 项浏览器回归；后端实测以 CI 日志、前端以 04 提供的 `/home/trae/b1-frontend-evidence/` 脚本/JSON/截图核对为准。
2. 未做动态渗透、XSS 验证、性能压测、备份恢复与离线安装演练；未对全部 88/135 接口逐项验收。
3. 死锁修复以 5 秒超时断言 + 真实浏览器 409 实测验证，未做双连接并发压测；`simulatedHttpResponses` 为脚本常量，未自动统计 mock 调用次数。

### 12.6 证据命令摘要

```text
# 提交与分支
$ git log --oneline -5 origin/b1/platform
# f5e95f8 B1 前端：进度台账与 TECH 回填适配提交 8fea3a0 与 CI 51594957812（保持待验收）
# 8fea3a0 B1 前端：适配 4f996ef 四项后端修复并完成真实浏览器回归（B1-FE-01/02/04/06）
# 7de9fc3 docs(b1): 登记 B1-FE-01/02/04/06 修复与范围外边界、B1-FE-05 裁决建议
# 4f996ef fix(b1): 修复 B1-FE-01/02/04/06 四项后端问题
$ git merge-base --is-ancestor origin/main HEAD && echo ok   # ok；origin/main=d8f85aa
$ git ls-remote --tags origin                                # 空

# CI（三组均 success）
$ gh run view 51591889012 --json headSha,headBranch,conclusion,event
# headSha=7de9fc343a659c5fea86b7c2f1baec95c51c75bb, conclusion=success
$ gh run view 51594957812 --json headSha,headBranch,conclusion,event
# headSha=8fea3a068ffaaf138889885b1511996ccf0d9c96, conclusion=success
$ gh run view 51595339603 --json headSha,headBranch,conclusion,event
# headSha=f5e95f89613b4438c3fd9ccee4a3738b9d3a346c, conclusion=success
# 日志：Rust 24 项通过（8+13+2+1）；Node 9 文件 58 项通过、typecheck/build 通过；迁移两次/账号分离 violations=0
# 证据：/home/trae/b1-frontend-evidence/e2e-results.json total=50 pass=50 fail=0 simulatedHttpResponses=0；35 张 PNG；run-e2e.mjs/seed.mjs

# 文档与基线（本地）
$ python3 scripts/ci/check_docs.py   # 通过
$ (cd docs/requirements && sha256sum -c SHA256SUMS.txt)   # 13/13 OK
```


---

## 13 B2 获客与销售批次独立验收（后端 `410a024` / 官网前台 `d55b7a8` / PC 后台 `ae727d0`）

> 验收日期：2026-12-25（北京时间）
> 验收人：05 独立质量与安全
> 验收对象：`origin/b2/backend`=`410a024`（实现 `484013b`，迁移至 0009）；`origin/b2/web`=`d55b7a8`（实现 `2d9a43a`，合并 `fe33f80` 提交 `6b926b5`）；`origin/b2/admin`=`ae727d0`（实现 `a308c94`，合并 `fe33f80` 提交 `1ebe469`）。基线 `b1/platform`=`787687e`。三头均满足：`origin/main` 为祖先、未合并 `main`、远程无 tag；web/admin 仅含 `fe33f80`，**未包含**后端终验 `484013b`。
> 依据：SRS 与 01–04 正式需求、专项操作权限与状态机矩阵、API/数据库详细设计、交互设计与 UI 规范、`docs/PRODUCT.md` B2、`docs/TECH.md` §12–§15、`docs/PROJECT.md` D-001～D-008、已批准 B2 范围裁定（P0-1：可独立实测项通过，跨批次依赖顺延）。
> 方式：只读审查代码/测试/迁移/文档；核对 GitHub CI 运行与日志；在 `/tmp/review` 只读 worktree 本地隔离库复跑测试；使用自建 PostgreSQL 18.7 隔离库与编译后的 `hope-api`（`410a024`）做黑盒探针；未修改被测实现代码，仅追加本记录并单独提交。压测按指令未做。
> 环境：Linux；本地 PostgreSQL 18.7（`/home/trae/pg`）；cargo 1.100.1/Rust stable（临时 cc-wrapper）；Node v22.23.4、pnpm 10.12.4（CI 为 Node 24；CI 日志已单独核对）；Chromium 157 可用。

### 13.1 结论

**不通过，当前不可转「已验收」。** 主要功能、46 项 Rust 测试、124/142 项前端单测、官网 53/53 实测与多数权限/幂等/状态机断言真实有效；但发现 **6 项阻断**，其中 3 项为高风险权限/安全缺陷（内置角色过度授权、公开写接口同源校验可绕过、报价审批可绕过），2 项为契约/回退缺陷（B2 动作接口缺版本校验、B2 回退误删 B1 站点权限），1 项为后台分支未对齐最终后端且证据不可复现。修复并补齐可核验证据后方可复验。

### 13.2 分支、CI、测试与证据真实性

| 项 | 结果 | 说明 |
|---|---|---|
| 分支基线/越界 | 通过 | 三头均含 `787687e`、`origin/main` 为祖先、未合并 main、无 tag；web/admin 含合并 `fe33f80`，均**不含** `484013b`（见 B2-QA-06）。 |
| CI 运行对应 | 部分失实 | `51648169706`(410a024)、`51647887084`(484013b)、`51633819763`(47dfb8c)、`51632597298`(0c8b83d)、`51635323707`(2d9a43a)、`51635896096`(d55b7a8)、`51645638187`(a308c94)、`51646001742`(ae727d0)、`51607375080`(7227f76)、`51624253234`(edc55a9)、`51626729484`(7be4de0) 均为 `success` 且 SHA 匹配；**但 `docs/PROJECT.md` D-006 引用的 `51632057906`(3f041a5) 实际为 `cancelled`**（见 B2-QA-07）。 |
| Rust 测试真跑 | 通过 | CI `410a024` 日志实测 `8 + 15 + 15 + 5 + 2 + 1 = 46` 项通过、0 失败；本地隔离 PostgreSQL 18.7 复跑 `cargo test --workspace --all-features` 同为 46 项通过（8 集成 + 15 集成 + 15/5/2/1 单元）。 |
| 前端测试真跑 | 通过 | CI `d55b7a8`：apps/web **14 文件 142 项**通过，apps/admin-web（B1 目录）9 文件 58 项通过；CI `ae727d0`：**17 文件 124 项**通过。本地 admin worktree `pnpm -r test` 17 文件 124 项通过、`typecheck` 通过；web worktree `apps/web` 14 文件 142 项通过（本地 Node 22 与 CI Node 24 不同，web 分支内嵌 B1 admin-web 的 typecheck 受本地版本影响失败，不计入验收对象）。 |
| 迁移/账号分离 | 通过 | CI 两次 `migrate` 输出 `migrations applied`，`check-separation` 输出 `violations=0`；本地新建库重复迁移与账号分离通过。回退演练见 B2-QA-05（演练通过但漏断言）。 |
| 官网 E2E 证据 | 通过（可核验） | `/home/trae/b2-web-frontend-evidence/e2e-results.json`：`totals={checks:53,passed:53,failed:0}`、`simulatedHttpResponses=0`（由 `mockedResponses.length` 自动计数，非硬编码）、`mockedRouteHandlersRegistered=0`、`hydrationErrors=0/uncaughtPageErrors=0`、`commit=2d9a43a`；43 张截图与 `EVIDENCE-INDEX.txt` 一致；SQL 夹具逐项登记为数据事实（域名核验、301 规则行、客户成员夹具），业务写走真实 HTTP。脚本未发现 `page.route/fulfill` 拦截；对 S18-N02/搜索受众/幂等/同源/维护态有硬断言。 |
| 后台 E2E 证据 | **失败** | `/home/trae` 与仓库内均无 `artifacts/b2-admin/e2e-results.json` 或 52 张截图；脚本默认 `OUT_DIR` 指向另一工作区 `/workspace/hope_rust_traeteam_1220-e22167td/artifacts/b2-admin`（`e2e-b2-helpers.mjs:22`，另有 `e2e-b2-p2.mjs:615/775/932` 硬编码路径），当前环境无法按默认复现；且 `E2E-08` 断言“pending 未分配线索对销售可见”，与最终后端 `410a024` 相反（见 B2-QA-06）。 |
| 夹具/模拟边界 | 通过（网页侧） | 后台脚本无 `page.route` HTTP mock，仅 CRM 部分失败注入 `e2e-b2-crm.mjs:354` 一次 503（标注为故障注入）；SQL 夹具限测试账号/客户成员绑定/域名核验/失权待办/SEO 行等，不冒充后端能力。 |

### 13.3 重点核验逐项结果

| # | 核验项 | 结果 | 证据与说明 |
|---|---|---|---|
| 1 | 范围与页面覆盖 | 通过（含如实占位） | 后台 `b2Catalog.ts` 42 个 UI 编号 = 模块 01 27 + 模块 02 13 + 模块 13 2（`UI-13-01/13-03`），与正式页面清单编号/标题一致；额外 `B2-INVENTORY` 与两个 alias 不计入 42。访客 12 页由 Nuxt 公开端实现、后台提供规格/快照核对；UI-01-26/27、UI-01-13 部分接口未开放，页面以禁用/空态如实说明，未虚报。小问题：b2Catalog UI-01-09 摘要仍写“API-01-002 未挂载”（见 B2-QA-08）。 |
| 2 | 权限与隔离 | **失败（阻断）** | 对象级鉴权、站点隔离、pending/pool 规则、`/portal/members` 企业管理员 403/自停/最后管理员保护、审计员跨站/跨主体读取拒绝均有实现与通过测试；但**内置角色默认权限过度授予**：`org_admin` 默认拥有全部 `crm_*`（可读客户明细）、`site_operator` 默认拥有 `cms_release/cms_submission` 等全站 all_authorized、`sales_manager` 为全企业 all_authorized（见 B2-QA-01）。审计员读取审计的跨站/跨主体边界测试通过；业务对象返回 403/404 语义与已登记 B1 差异一致。 |
| 3 | 幂等与版本 | **部分失败** | 首响应快照与重放同形、无 `replayed`、无整行泄露（`it_b2_p0_idem_replay_snapshot_and_confirm_authz` 断言报价确认首响应恰为 `confirmed_at/delivery_id/row_version`、重放 `data` 全等、无 `discount/seller_id/customer_id/terms/subtotal/total`）；同键异参 409；报价确认非接收人 409 `02_021_STALE_QUOTE` 且 `data=null` 不含 `confirmed_at`；PATCH/创建类 If-Match 412/428 有校验。**但多数 B2 状态动作端点未校验 If-Match**（缺 428、旧版本仍 200，见 B2-QA-04）。 |
| 4 | 公开面安全 | **失败（阻断）** | Host 必须命中已核验未解绑域名、真实跨站/伪造 Origin/Origin:null/无来源头均 403、维护/停用/未发布 409 且零落库；匿名搜索受众三重过滤（页面/区块 payload）与缺联系方式 200+failed 留存测试通过；未核验附件不可读、仅原访客可查结果。**但空值 `Origin:`/`Referer:` 头可绕过必须来源校验并成功落库**（见 B2-QA-02），所有公开写接口共用 `verify_public_request`，影响面覆盖表单提交、访客会话、咨询消息、访客附件申请/完成。 |
| 5 | 跨模块流程与状态机 | **部分失败** | 发布原子切换/旧批次 replaced/恢复新建 `rollback_id` 不覆盖历史/草稿不影响线上/停站保留 CRM 历史通过；线索转化单事务、部分失败不重跑且不重复建客户（`crm_conversion` 唯一）通过；客户五维/合并申请审批前不迁移、非申请人主管裁定后同事务迁移并写 `merged_to` 通过；演示完成自动生成 `crm_follow`（`demo_id` 唯一、仅 1 条）通过；SEO 巡检自动置 `fixed`、`ignored` 不自动关闭、人工 A01 返回 422 通过；坐席接管独占 409/回复 If-Match/transcript 过滤 internal/会话撤销后 `/auth/me` 401 通过。**但报价 `SM0228-1-A03 pending→active` 未校验审批人与审批依据，可自批绕过**（见 B2-QA-03）。 |
| 6 | B1 收口项回归 | 通过 | FE-03：`logout` 响应 `Set-Cookie: hope_session=; ... Max-Age=0`，旧令牌 `/auth/me` 401（`b1_integration` 断言响应头与审计）；FE-05：`sys_entity/sys_profile` 按组织管理规则、新主体可见/停用启用/默认主体切换测试通过；R13：`allowed_customer_ids` 由规则 `scope_spec.customer_ids` + 有效协作填充，客户成员读取正负向通过；R14：审计员可在站点闭合内见未知账号登录拒绝与客户域事件、跨站/跨主体拒绝测试通过；R15：5 分钟一次性码仅存摘要、同键重放不新建会话、新键复用已核销码 409、`switch_context` 返回 `row_version` 且同键重放轮换令牌；R16：`redact_json` 含 `legal_no/billing/tax_no`，实体审计明文 0 命中。 |
| 7 | 证据真实性 | **部分失败** | CI 运行号与测试数基本真实（见 §13.2）；但后台 E2E 结果/截图不可核验、脚本硬编码旧工作区路径、断言与最终后端冲突；`PROJECT.md` D-006 引用已取消运行（见 B2-QA-06/07）。官网 53/53 结果 JSON、截图、夹具登记与自动 mock 计数可核验。 |
| 8 | 边界与顺延 | 通过（审批须补服务端守卫） | 定时发布：后端 `publish_scheduled` 返回 0、`create_release` 忽略 `scheduled_at` 即时生效，前端选择器禁用；PDF/Excel：仅 4 类 CSV 受控导出、前端按钮禁用；对象存储直传：未实现（`sys_file_blob` base64），页面注明；SSE/WS：访客 `/socket` 返回 426 `01_024_REST_POLLING`、后台团队 Tab 禁用；AI 客服/销售助手：无外部模型，界面明示未启用；审批中心 B5 未开放且前端报价 a03 禁用。**但“审批 B5 顺延”不能豁免已存在的 A03 边服务端无审批依据校验**（B2-QA-03）。文档与代码未发现把顺延项宣称已完成。 |

### 13.4 阻断项

#### B2-QA-01（高，阻断）内置角色默认权限过度授予，违反正式角色边界

- **位置**：`migrations/20261224000400_b2_cms_crm.sql:1385-1560`（role `...0001` org_admin 获得全部 `crm_*`/`cms_*` all_authorized；role `...0002` site_operator 获得 `cms_release`、`cms_submission` 等全部 `cms_*` all_authorized 且无 `scope_spec.site_ids`；role `...0004` sales_manager 全部 `crm_*` all_authorized 空范围）。依据：SRS §9.3/03 正式需求 §3.3 角色表、`PRODUCT.md` §4.1 与 DIFF-D-08。
- **预期**：`org_admin` 默认不得查看客户明细（CRM 接口应 403/空列表，需另行授权）；`site_operator` 默认仅限获授权站点的装修/内容/表单配置/统计，正式发布、原始留资、跨站资料须另行授权；`sales_manager` 须限定核定部门/团队范围，不得默认全企业。
- **实测**：
  - bootstrap 管理员（org_admin）`GET /api/v1/staff/records/crm-customer` → **200** 返回客户明细；规则表存在 `org_admin|crm_customer|*|all_authorized` 等。
  - 新建仅绑定 `site_operator` 的员工（会话 `site_id=null`）登录后：`GET /api/v1/staff/records/cms-submission` → **200** 读原始咨询列表；`POST /api/v1/staff/sites/{site}/releases`（带合法 If-Match）→ **200** `status=active` 正式发布成功。
- **复现命令（摘要）**：隔离库 `migrate`→`bootstrap-admin`→`psql` 插入仅绑定 role `01900000-0000-7000-8000-000000000002` 的 active 员工/账号/绑定→`/auth/sessions` 登录→调用上述 GET/POST。`curl -b cookie .../records/cms-submission` 返回 200；`curl -b cookie -X POST .../releases` 返回 200。
- **影响**：组织管理员默认可读全部客户 PII/商机/报价；官网运营可绕过“正式发布/原始留资另行授权”并因规则空范围在未绑站会话下跨站读取；销售主管默认全企业范围。属服务端权限边界失效，前端裁剪无法弥补。
- **修复与复验**：新增迁移/修正种子规则（不得改已发布迁移则追加修订迁移）：org_admin 去除 `crm_*` 与未批的 `cms_submission/cms_release` 等；site_operator 按站点 `scope_spec.site_ids` 限定并移除/降级正式发布与原始留资默认授权（或分离专用权限点/角色）；sales_manager 改为部门/指定范围。补集成断言：org_admin 调 CRM 403/空列表；site_operator 默认发布/原始咨询 403、获授权站点内允许操作 200；销售主管不得读范围外团队数据；重新跑 CI。

#### B2-QA-02（高，阻断）空值 `Origin:`/`Referer:` 绕过公开写同源校验并落库

- **位置**：`crates/crm/src/public.rs:110-125`（`require_origin && origin.is_none() && referer.is_none()`；后续循环对空白候选 `if !candidate.trim().is_empty()` 跳过）与 `apps/api/src/extract.rs:151-153`（空头返回 `Some("")`）。影响表单提交、访客会话、聊天建会话/发消息、访客上传 init/complete 全部公开写接口。
- **预期**：写请求必须携带与 `Host` 同源的非空 Origin 或 Referer；空值/空白/`null` 一律 403 `ORIGIN_FORBIDDEN` 且 0 落库（TECH §13.1、验收重点 4）。
- **实测（编译 `410a024` 真实 API + 隔离库，Host=`a.example.test`，有效表单 `01a2a974-7000-7000-8000-000000000004`）**：
  - 无 Origin：`403 ORIGIN_FORBIDDEN`，0 行（符合预期）。
  - `Origin:` 空头（`curl -H 'Origin;'`）：**200 `{receipt:...}`**，`cms_submission` 新增 1 行。
  - `Referer:` 空头（`curl -H 'Referer;'`）：**200 `{receipt:...}`**，`cms_submission` 新增 1 行。
  - `Origin: null`：403；合法 `Origin: http://a.example.test`：200。
  - DB 实测 3 行（probe-B/probe-D/probe-E），空头两行落库。
- **影响**：任何非浏览器客户端或可控制空头的请求可绕过服务端同源/CSRF 防线写入公开表单/会话/消息/附件，与“无来源/伪造来源均拒且零落库”直接冲突。
- **修复与复验**：将空/纯空白 Header 视为缺失（`header_str` 过滤或 `verify_public_request` 先 trim 判空），要求至少一个非空同源候选；补集成测试：空 Origin、空白 Origin、空 Referer、仅空头组合均 403 且零落库；所有公开写接口共用验证的回归断言。

#### B2-QA-03（高，阻断）报价 `SM0228-1-A03 pending→active` 未校验审批人与审批依据，可自批绕过

- **位置**：`crates/crm/src/crm.rs:2481-2554`（`transition_quote` 对 `("pending","sm0228-1-a03")` 直接置 `active`，无审批人/`approval_id`/`wf_instance` 校验）；`apps/api/src/handlers/b2.rs:1899-1928`（仅校验规则动作，不校验 If-Match/审批依据）。正式依据：`数据库详细设计` SM0228-1-A03（审批人；全部通过且未过期；校验审批依据）、`PRODUCT.md` §1.2（无审批依据不可通过）与 §4.6/5.1。
- **预期**：无有效审批依据时 A03 必须拒绝（403/409/422，不得 active）；审批人不得与提交人自审（按 B5 审批规则/最小凭据校验）。B5 审批中心顺延不等于该边可在服务端无条件放行。
- **实测（隔离库真实 API；bootstrap 管理员同一账号）**：
  - `POST /staff/actions/crm-quote/{id}/sm0228-1-a01`（无 If-Match）→ **200** `status=pending`，`row_version=2`。
  - 同一账号 `POST .../sm0228-1-a03`（无 `approval_id`，无审批人切换）→ **200** `status=active`，`row_version=3`；DB 查询 `status=active,current_flag=t,approval_id=NULL`。
- **影响**：任何有 `crm_quote` 动作权限的销售/管理员可绕过送审审批直接激活报价并对外投递，服务端审批控制失效；前端按钮禁用不能替代服务端判断（团队规则/AGENTS §5）。
- **修复与复验**：A03 在服务端校验审批凭据（有效 `approval_id` 对应 `wf_instance` 通过且审批人具备权限、非提交人自批），无凭据拒绝；若 B5 未交付则明确禁用该边返回明确业务错误。补负向/正向集成测试：无审批依据 403/409、自批拒绝、有效审批凭据（可夹具）可激活；同步修正文档。

#### B2-QA-04（中高，阻断）B2 状态动作接口普遍忽略 `If-Match`，缺 428/412 版本并发保护

- **位置**：`apps/api/src/handlers/b2_ops.rs` 仅 `patch_domain`、`patch_directory`、`chat_reply`、`patch_contact`、`reschedule_demo`、`portal_members` 相关读取 `if_match`；`transition_domain/directory/page/seo_rule/seo_issue/prompt/chat/customer/collaborator/route_*/pipeline/demo` 等动作与 `apps/api/src/handlers/b2.rs:1899-1941` 的 `transition_quote`、`transition_opportunity`、`transition_customer` 等均未传入 `if_match`，服务层 `check_if_match` 不执行。对照 B1 `transition_site` 已强制 `if_match`。
- **预期**：状态迁移/业务动作须按 PRODUCT §5.1 校验 `If-Match`（缺失 428 `VERSION_REQUIRED`、旧版本 412 `STALE_VERSION`）；写操作携带原版本防并发覆盖。
- **实测**：对报价 `sm0228-1-a01`：不带 `If-Match` → **200** `pending`；带 `If-Match: "999"`（当前版本 3/4）→ 仍 **200** `pending`（`row_version` 递增）。预期分别 428/412。
- **影响**：状态动作失去乐观锁，前端默认携带的 If-Match 形同虚设，并发/重放场景可基于旧视图执行覆盖或越序动作；与 B1 已验收的版本契约不一致。
- **修复与复验**：为全部 B2 状态动作/配置动作 handler 传入 `if_match(&headers)` 并在服务层 `check_if_match(true, ...)`（或按契约明确豁免的创建类接口），统一 428/412；补集成测试覆盖缺失/过期/正确 If-Match；前端现有携带头无需改。

#### B2-QA-05（中高，阻断）B2 主回退脚本误删 B1 基线 `cms_site` 权限，回退后 B1 站点管理不可用

- **位置**：`scripts/db/b2_cms_crm_rollback.sql:10-12` 执行 `DELETE FROM iam_rule WHERE resource LIKE 'cms_%' ...`，无差别删除 B1 已存在的 `cms_site` 规则（`migrations/20261224000100_b1_platform.sql:558-568`）；`scripts/db/b2_cms_crm_rollback.sql` 未恢复 B1 规则。`it_15_04`（`apps/api/tests/b1_integration.rs:4914-4926`）仅断言表被删除、未断言 B1 `cms_site` 规则保留。TECH §12.5 声称回退“不改写 B1 表数据”。
- **实测**：新建库迁移 0001–0009 后 `SELECT count(*) FROM iam_rule WHERE resource='cms_site'` → **13**（org_admin 与 site_operator 合计）；按 0009→0008→0007→0006→0005→0004 顺序执行全部 B2 回退脚本后 → **0**（org_admin=0，site_operator=0）。B1 仅回退到基线态丢失站点创建/查看/启停等权限。
- **影响**：生产/演练按文档回退 B2 后，B1 站点登记与官网配置权限全部消失，B1 功能不可用；回退脚本与“仅删 B2 追加、不改写 B1”文档矛盾。
- **修复与复验**：回退只删除 B2 新增资源规则（排除 `cms_site` 既有 B1 规则）或先备份/恢复 B1 规则；同步 `it_15_04` 在 B2 回退后断言 `cms_site` 规则数恢复为 B1 基线并验证 org_admin/site_operator 仍可读站点；重跑迁移两次/回退/重迁移演练。

#### B2-QA-06（中高，阻断）PC 后台分支未对齐最终后端 `484013b`，E2E 断言语义冲突且后台 E2E 证据不可核验/不可默认复现

- **位置/事实**：`git merge-base --is-ancestor 484013b origin/b2/admin` 为否（admin 仅合并 `fe33f80`）。`apps/admin-web/scripts/e2e-b2-crm.mjs:176-180` 断言“fe33f80 G20 shared 口径：未分配 pending 线索对销售列表可见”；而最终后端 `484013b` 的 `load_target` 仅对 `pool` 共享、`pending` 仅 `all_authorized` 可见，且 `it_b2_p1_scope_and_field_mask`（`b2_integration.rs:4523-4553`）断言销售列表不含 pending、详情 403——两者互斥，后台 32/32 无法在最终后端 `410a024` 上成立。`b2Catalog.ts:480` 仍以 pending 共享作 G20 证据、`:622-628` 仍将 G24（演示不自动跟进）列为活动缺口、`:630-636` 仍列 G25（单条 GET 405）；`DemosView.vue:271,319` 提示“不自动建 crm_follow”；`LeadsView.vue:490` 称销售可见 shared 未分配记录；`docs/TECH.md` §12.9.3 观察 1/2/3/5 已被 `484013b` 变更。后台 `docs/TECH.md` §12.9.4 声称结果 JSON/52+ 截图在 `artifacts/b2-admin/`，但仓库与 `/home/trae` 均无；`e2e-b2-helpers.mjs:22` 默认 `OUT_DIR=/workspace/hope_rust_traeteam_1220-e22167td/artifacts/b2-admin`，`e2e-b2-p2.mjs:615/775/932` 亦硬编码该不存在路径，默认运行无法生成证据。
- **预期**：三头组合（backend 410a024 + web d55b7a8 + admin ae727d0）须完成联调一致验收；后台 E2E 32/32 与截图/JSON 针对最终后端可复现并存放可核验共享目录；文档/页面缺口描述与最终后端一致、不虚报。
- **实测/核对**：CI `51645638187`(a308c94) 仅证明 fe33f80 基线；admin 文档/代码仍按旧口径；本地及共享目录未找到 admin 结果 JSON/截图；按当前脚本默认运行会因 E2E-08 断言与最终后端冲突失败且截图路径不存在。后台单测 124 项与 typecheck 通过，但不能覆盖浏览器全链路冲突。
- **影响**：B2 最终组合缺少可信的后台端到端回归证据；旧断言与页面文案误导验收（pending 可见、演示不生成跟进、成员管理无管理员限制等），若按旧测试执行会产生假失败/假通过。
- **修复与复验**：将 `b2/admin` rebase/merge 到含 `484013b` 的后端（或明确最终集成分支），更新 E2E-08（pending 不可见/入池后可见）、补充演示完成自动生成 `crm_follow`、普通客户成员 `/portal/members` 403、单条 GET 200、SEO 自动修复/人工 A01 拒绝等断言；更新 b2Catalog/DemosView/LeadsView/TECH/PROGRESS 文案与缺口台账（移入 RESOLVED）；把 OUT_DIR 与截图路径改为可配置且默认仓库内/共享目录；在最终后端重新跑 32/32（或扩充场景），提交 `e2e-results.json` 与全部截图到 `/home/trae/...` 等可核验位置并核对 `gitCommit`。

### 13.5 非阻断问题、残余与未测项

- **B2-QA-07（低，文档准确）**：`docs/PROJECT.md` D-006 将实现提交 `3f041a5` 的 CI 写为 `51632057906`，实际该运行 `cancelled`；成功证据为随后测试提交 `0c8b83d` 的 `51632597298`（四任务 success）。请更正运行号或标注 cancelled 并引用成功运行。
- **B2-QA-08（低，文档/前端适配）**：① 后端 `docs/PROGRESS.md` 文首更新时间 `00:25`、B2 行 `2026-12-24 22:50`，未反映最终 `484013b/410a024`（提交时间 2026-12-25 02:56），与台账“每次同步时间”约定不符；② admin `b2Catalog.ts` UI-01-09 摘要仍称“API-01-002 未挂载时如实标注”（已挂载）；③ admin `b2Permissions.ts` portal member 权限点仍映射 API-09-087/088，未映射新 `API-01-132/133/134` 与管理员身份，普通成员会看到编辑/停用按钮后收到 403（服务端安全但体验/文档不一致）；随 B2-QA-06 修复一并更新。
- **残余/已登记边界**：客户合并“不同签约主体/不同信用代码禁止直接合并”除 `merged_to` 检查外未实现主体/信用代码校验（依赖 B3/TBD-23，已在 PRODUCT 登记）；S18-05/06/07/09/10 中合同/回款/AI/注册审核等跨批次部分仍顺延；报价/客户回收站恢复、意向产品手工写、商机日常转交、标签写等接口仍未挂载且前端禁用说明；B1-ACC-03 测试缺口仍登记；`sys_delivery_outbox` 仍为默认带外投递边界（部署前必须替换）。
- **未测/限制**：按指令未做压测；未做动态渗透、XSS 扫描、性能/恢复/离线安装；未本地复跑官网/后台浏览器 E2E（官网以共享证据 JSON/截图/脚本与本地单测核对；后台证据缺失见 B2-QA-06）；本地 Node 22 与 CI Node 24 不同，类型/测试结论以 CI 日志为准并已本地复跑 Rust 46、admin 124、web 142。

### 13.6 通过项证据摘要（本地与 CI）

```text
# 分支与合并
$ git rev-parse origin/b2/backend origin/b2/web origin/b2/admin
410a0248... d55b7a808... ae727d065...
$ git merge-base --is-ancestor 787687e <head>            # 三头均 ok
$ git merge-base --is-ancestor origin/main <head>        # 三头均 no（未合并 main）
$ git ls-remote --tags origin                            # 空
$ git merge-base --is-ancestor 484013b origin/b2/web     # no
$ git merge-base --is-ancestor 484013b origin/b2/admin   # no（见 B2-QA-06）

# CI（关键；结论来自 gh run view）
410a024 -> 51648169706 success；484013b -> 51647887084 success；47dfb8c -> 51633819763 success
0c8b83d -> 51632597298 success；3f041a5 -> 51632057906 cancelled（见 B2-QA-07）
2d9a43a -> 51635323707 success；d55b7a8 -> 51635896096 success
a308c94 -> 51645638187 success；ae727d0 -> 51646001742 success
# 日志：Rust 46 项通过；web 14 文件 142 项；admin 17 文件 124 项；迁移两次 applied；violations=0

# 本地复跑（隔离 PostgreSQL 18.7）
$ cargo test --workspace --all-features
  8 passed + 15 passed（集成 b1/b2）+ 15/5/2/1 passed（单元）= 46 passed, 0 failed
$ (admin worktree) pnpm -r --if-present typecheck && pnpm -r --if-present test
  17 files / 124 passed；typecheck ok
$ (web worktree) pnpm --filter @hope/web test
  14 files / 142 passed
```

- **正向功能**：发布快照/恢复/草稿隔离/停站保留 CRM、线索转化防重、公海并发领取与回收、保护期/待办、客户五维与合并迁移、演示完成唯一 `crm_follow`、SEO 消失问题自动 `fixed` 与人工 A01 422、坐席独占与撤销 401、幂等首响应快照同形、报价确认非接收人 409 无 `confirmed_at`、成员管理员 403/自停/最后管理员保护、pending 仅主管可见/入池共享脱敏、审计员跨站跨主体拒绝、B1 收口六项均为真实通过（对应 `b2_integration` 15 项、`b1_integration` 8 项与官网 53 项检查）。
- **官网证据**：`/home/trae/b2-web-frontend-evidence/e2e-results.json` 53/53、commit `2d9a43a`、`simulatedHttpResponses=0`（自动计数）、43 张截图；S18-N02 `200+failed 留存+无线索+可重试`、搜索受众三重过滤 0 命中、幂等首响应同形、Host/Origin/维护/停站真实码均通过。
- **顺延边界**：定时发布/PDF/Excel/对象存储直传/团队 SSE/AI/审批中心在页面与代码中保持禁用或降级说明，未发现伪造成功；审批项须同时修复 B2-QA-03 服务端缺口。

### 13.7 复验条件与结论

**当前结论：不通过（6 项阻断未关闭），不可转「已验收」。** 复验需同时满足：

1. B2-QA-01 修正内置角色规则（org_admin/site_operator/sales_manager 边界与站点范围）并以非 org_admin 账号补正负向集成断言。
2. B2-QA-02 拒绝空/空白 Origin/Referer，补负向测试，确认全部公开写接口 403 且零落库。
3. B2-QA-03 为 `SM0228-1-A03` 补服务端审批人/审批依据校验并补负向/正向测试。
4. B2-QA-04 为全部 B2 状态动作/配置动作补 If-Match 428/412 校验与测试。
5. B2-QA-05 修正 `b2_cms_crm_rollback.sql` 保留 B1 `cms_site` 等基线规则，并在回退演练中断言。
6. B2-QA-06 让后台分支合入最终后端（含 484013b），更新旧口径/缺口台账/E2E 断言，在最终组合上重跑并提交可核验的 `e2e-results.json` 与截图（路径默认可复现、逐项夹具登记、无 HTTP mock）。
7. B2-QA-07/08 更正 CI 运行号引用、台账时间与过期页面/权限映射说明；重新提交 CI 四任务全绿与第 1–6 项复测证据后，由 05 独立复验并更新 `docs/PROGRESS.md` 状态。
8. 复验时仍禁止合并 main、打 tag、部署、生产操作与压测（压测另行批准）。


---

## 14 B2 批次独立复验（通过，六项阻断关闭，可转「已验收」）

> 复验日期：2026-12-25（北京时间）
> 复验人：05 独立质量与安全
> 复验对象：`origin/b2/backend`=`612e24a`（修复 `328fef7`，含迁移 0010 与回退 `4868288`；本地/CI Rust 50 项）；`origin/b2/admin`=`1f9bf9c`（合并最终后端 `9617338`，含 `612e24a`/`328fef7`/`484013b`；129 项前端测试；E2E 33/33、`backendDefectsFound=0`）；`origin/b2/web`=`fd4d192`（合并 `987116d`，含 `612e24a`；业务代码相对 `1617367` 0 改动；142 项测试；E2E 53/53）。基线 `b1/platform`=`787687e`；三头仍未合并 `origin/main`、未打 tag。
> 依据：首轮 `§13` 六项阻断与复验条件、SRS/01–04/权限与状态机矩阵/API 与数据库详细设计、`PRODUCT.md`、`TECH.md` §12–§15、`PROJECT.md` D-001～D-008 及本轮复验要求。压测按指令未做。
> 环境：Linux；隔离 PostgreSQL 18.7（`/home/trae/pg`，端口 55434 临时库）；Rust stable（cargo 1.100.1）；本地 Node v22.23.4（CI 为 Node 24，关键计数以 CI 日志及本地 Rust/探针交叉核验）；真实 `hope-api`（`612e24a` 编译）黑盒探针；只读审查代码/测试/迁移/证据，仅追加本记录。

### 14.1 结论

**通过。首轮 6 项阻断全部关闭并复验通过；前轮已通过项回归无退化；可转「已验收」。** 无剩余阻断项。仅保留两项不影响放行的观察（见 §14.5）与未执行项（压测、未合并 main/tag/部署）。证据位置：

- 验收记录：本文件 §13（首轮）、§14（复验）；三分支均已推送本记录提交（`b2/backend`、`b2/web`、`b2/admin`）。
- 官网证据：`/home/trae/b2-web-frontend-evidence/`（`e2e-results.json` 53/53、43 张截图、`seed-summary.json`、`gates/EVIDENCE-INDEX.txt`、`ssr-html/`；JSON `commit=1617367`、`simulatedHttpResponses=0`）。
- 后台证据：`/home/trae/b2-admin-evidence/`（`e2e-results.json` 33/33、`backendDefectsFound=0`、`backendDefects=[]`、57 张截图；`gitCommit=1f9bf9c`；夹具逐项登记）。
- CI：`612e24a`→`51657450737`、`328fef7`→`51657143865`、`1f9bf9c`→`51662250075`、`fd4d192`→`51664751315`、`1617367`→`51664360255`，均四任务 `success`；日志实测 Rust `8+19+15+5+2+1=50` 项、web `14 文件 142 项`、admin `18 文件 129 项` 全部通过。

### 14.2 六项阻断逐项复验

| 编号 | 结果 | 实测/证据 |
|---|---|---|
| B2-QA-01 角色最小权限 | **关闭** | 迁移 `20261224001000_b2_role_least_privilege.sql`：实测规则表 `org_admin crm_* = 0`、`site_operator cms_release/cms_submission = 0`、site_operator 其余 `cms_*` 均带 `require_site`、sales_manager 业务 CRM 收敛 `self_and_subordinates`。本地真实 API 探针：org_admin `GET /staff/records/crm-customer` → **403**；site_operator（无站点会话）`GET /staff/records/cms-submission` → **403**、`POST /staff/sites/{id}/releases` → **403**；sales_manager 跨团队客户详情 → **403**、列表 `items=[]`。`it_b2_qa01_role_least_privilege` 通过；后台 E2E-33 验证纯 org_admin/site_operator/主管团队范围正负向及显式授权路径、本站页面不误禁用。 |
| B2-QA-02 空来源同源绕过 | **关闭** | `crates/crm/src/public.rs` 先将 Origin/Referer `trim` 后空值视为缺失。直连真实 API 探针（Host=`a.example.test`）：无 Origin / 空 `Origin:` / 空 `Referer:` / 双空 均 **403 `ORIGIN_FORBIDDEN`**，`cms_submission` 仅合法同源 1 行落库；合法 `Origin: http://a.example.test` → **200** 不误伤。`it_b2_qa02_empty_origin_referer_rejected` 通过；官网 E2E 53/53 新增 BFF 4 组 + 直连后端 4 组空/空白/双空用例及访客会话空来源全部 403 零落库，合法 Origin+空 Referer 200 对照通过。 |
| B2-QA-03 报价审批绕过 | **关闭** | `crm.rs` A03 强制 `approval_id` 指向已通过 `wf_instance` 并校验 resource/object_id/action/source_version/state/未消费/申请人=报价人/复核人≠申请人且具备复核资格；消费 `UPDATE ... WHERE consumed_at IS NULL` 与状态迁移同事务，失败回滚不消费。本地真实 API：a01 提交后 A03 无审批单 → **422 `02_078_APPROVAL`**，报价保持 `pending`、`approval_id=NULL`、`row_version=2`。`it_b2_qa03_quote_approval_binding_and_self_review` 覆盖缺审批单、对象/动作/版本不符 422、本人自审 422 且审批单未消费、非指定复核人拒绝、指定复核人批准 200 `active` 且 `approval_id` 写入、审批单一次性消费、同单复用 422 不放行。后台报价 A03 按钮因 B2 无审批创建接口继续禁用并更新文案。 |
| B2-QA-04 If-Match 428/412 | **关闭** | 18 类状态动作统一读取 `if_match`（`b2_ops.rs`/`b2.rs` 共 49 处）。本地真实 API（销售主管本人报价）：a01 缺 If-Match → **428 `VERSION_REQUIRED`**；旧版本 `999` → **412 `STALE_VERSION`**；正确版本 `1` → **200** `pending` 且 `row_version=2`。`it_b2_qa04_transition_if_match_required_and_stale` 逐项覆盖 18 类动作 428/412；后台 E2E-33 覆盖 UI 真实 412 双栏版本对照确认后重提成功、428 提示重取并重拉最新版本重发。 |
| B2-QA-05 回退误删 B1 权限 | **关闭** | `b2_cms_crm_rollback.sql` 改为按显式 B2 资源清单删除（含 `portal:site_code`），不再通配 `cms_%`。独立空库演练 `migrate` 后按 `0010→0009→0008→0007→0006→0005→0004` 执行全部回退：`cms_site` 规则 **13→13**（org_admin/site_operator/auditor 条目完整），B2 业务规则清零（剩余 13 条即 `cms_site`）。`it_15_04` 已纳入 0010→…→0004 顺序并断言回退前后 `cms_site=13`、portal 基础规则保留、B2 规则/表清零、重迁移通过。 |
| B2-QA-06 后台对齐与证据 | **关闭** | `b2/admin` 已含 `612e24a`、`328fef7`、`484013b`、`9617338`。E2E-08 已按新口径断言销售不可见 pending/详情 403、入池 pool 共享掩码；E2E-31 断言完成生成唯一 `crm_follow` 且响应 `follow_id`；G24/G25 已移入 RESOLVED、DemosView/LeadsView/b2Catalog 旧文案已更新，单条 GET、SEO A01/自动 fixed、审批/续费禁用保持。共享证据 `/home/trae/b2-admin-evidence/e2e-results.json`：`gitCommit=1f9bf9c`、33/33、`backendDefectsFound=0`、57 张 PNG；脚本已去除 `/workspace` 与 npx 哈希硬编码（`REPO_ROOT`/环境变量/共享目录同步），默认命令可复跑；夹具逐项登记，业务写走真实 HTTP/Chrome。官网 `fd4d192` 含合并 `987116d`，相对 `1617367` 业务代码 0 改动，E2E 53/53、43 张截图、`simulatedHttpResponses=0`。 |

### 14.3 QA-08、文档与 QA-07/续费核对

- **B2-QA-08（门户成员）**：`it_b2_p2_crm_ops` 断言普通客户成员对 `GET /portal/members`、`PATCH /portal/members/{id}`、`POST /portal/members/{id}/disable` 三接口均 **403**；企业管理员列表/编辑/自停 409/停用成功；停用撤销本企业角色绑定且被停用账号 `/auth/me` → **401**。后台 E2E-32 实测三接口 403、普通成员 UI 无成员表/编辑/停用按钮（计数 0）、停用后绑定撤销且会话 401、员工域调用 403、本人停用保护 409。权限点已改 exact 映射 `API-01-132/133/134`。
- **文档**：`docs/PROJECT.md` D-006 已更正为「原运行 `51632057906` 因后续推送并发被取消；成功验证运行 `51632597298`，含测试提交 `0c8b83d`，四任务 success」；`docs/PROGRESS.md` 时间戳已更新（backend 文首/B2 行 `2026-12-25 03:57`、admin `04:26`、web `04:50`），B2 保持「待验收」待转状态。
- **QA-07 澄清**：首轮 `B2-QA-07` 仅为「D-006 引用已取消 CI 运行号」的文档准确性问题，与续费无关，现已关闭。
- **续费顺延（UI-01-27）**：归属模块 07/合同 B4 顺延并由页面明示占位。官网分支 `/portal/renewals` 匿名 302 至登录、登录后为守卫占位页：**0 `<form>`、无 `API-01-135` 伪造接口声明**，`Cache-Control: no-store` + `noindex`，E2E 检查通过。后台预览页 UI-01-27 仍有禁用态「续费说明 note」输入与规则说明折叠（`CustomerSectionView.vue:454-462`），按钮禁用、零请求、无伪造接口，属如实展示但非字面「零表单/无续费文案」；作为非阻断观察见 §14.5，若口径要求后台同样零表单可在后续清理，不影响 B4 顺延结论。

### 14.4 回归与前轮已通过项

- 本地复跑 `cargo test --workspace --all-features`：**50 项通过**（`b1_integration` 8 + `b2_integration` 19 + 单元 15/5/2/1；含首轮全部用例及新增 `it_b2_qa01~qa04`，含 `it_15_04` 回退演练），0 失败；迁移两次 applied、`check-separation` `violations=0`。
- CI 日志/运行保持：Rust 50、web 142、admin 129 全部通过；三头 CI 最新运行均四任务 `success`。
- 前轮通过项无退化：幂等首响应快照与重放同形/同键异参 409/报价确认非接收人 409 无 `confirmed_at`、pending/pool 规则、门户管理员/最后管理员保护、审计员跨站跨主体拒绝、发布/恢复/草稿/停站、线索转化防重、客户五维与合并、演示唯一 `crm_follow`、SEO 自动 fixed 与人工 A01 422、坐席撤销 401、B1 收口 FE-03/FE-05/R13–R16，均由本轮本地 50 项测试、前端 142/129 测试与 E2E 53/53、33/33 正向覆盖。
- 边界：定时发布、PDF/Excel、对象存储直传、SSE、审批中心 B5、AI B5 仍按 TECH §14.5 禁用/降级；后台 E2E-32/33 验证禁用状态保持。官网 BFF `/portal/renewals` 占位核验通过。

### 14.5 残余观察与未测项（非阻断）

1. **后台 UI-01-27 续费预览**：页面含禁用态备注输入与规则确认文案折叠（非提交入口、无接口调用），与「页面为明示占位（零表单、无续费文案）」的字面口径存在差异；建议后续与官网/后台统一为纯占位或保留为明确只读说明；不影响续费 B4 顺延与验收结论。
2. **后台 E2E 单次故障注入**：`e2e-b2-crm.mjs:385` 对批量分配第 3 步在浏览器层注入一次 503 以验证部分失败与仅重试失败项，属测试故障注入而非后端能力 mock；其余业务与证据为真实 HTTP/Chrome，夹具已逐项登记。
3. **未测/未执行**：压测按指令未做；未合并 `origin/main`、未打 tag、未部署、未接触生产库；动态渗透与离线安装/备份恢复不在本轮范围。
4. **状态流转**：`docs/PROGRESS.md` B2 当前仍为「待验收」，由助理/负责人按 05 复验结论办理转「已验收」；本记录仅代表 05 独立复验意见。

### 14.6 最终结论

**B2 批次独立复验通过，6 项阻断（B2-QA-01～B2-QA-06）全部关闭，无剩余阻断，可转「已验收」。** 验收依据为上述三头提交、共享证据目录、CI 运行与本地复测记录；后续发布/合并 main/压测仍需另行批准。

---

## 15 B3 S1 模块 03 合同管理独立质量验收（不通过，5 项阻断；不可转「已验收」）

> 验收日期：2026-12-25（北京时间）
> 验收人：助理（按负责人本轮授权独立质量验收；只读审查，未修改任何实现、迁移、契约或前端代码，仅在三分支分别追加本节 `QUALITY.md`）
> 验收对象：`b3/contract`=`76d2d13`（修复 `1e61734`）、`b3/frontend`=`d11332e`（合并 `76d2d13`/`26b03c4` 后复跑）、`b3/product`=`26b03c4`；基线 `origin/main`=`d8f85aa` 未被替换，三分支未合并 main、无 tag、未部署。
> 验收依据：02 正式需求 §1/§5、SRS §19、数据库详细设计 03.01–03.12、API 接口详细设计 API-03-001～058、专项权限与状态机矩阵（模块 03 无 G 专项；按 DB/SM03xx/UI-03 口径）、SRS §19 页面交互、`PRODUCT.md` 3.4/5.5/6.8/6.9、`TECH.md` §15、`PROJECT.md` D-010。压测按指令未做。

### 15.1 结论

**不通过。当前不可转「已验收」，`docs/PROGRESS.md` 应保持「待验收」。** 核心表结构、58 接口、迁移回退、幂等首响应、If-Match 428/412、审批凭据一次性消费与复用拒绝、变更生成新版本/原版替代、字段策略裁剪与客户门户 scope/撤权、纯 org_admin/只读最小权限等主体能力经独立实测通过；但独立黑盒探针在真实 `hope-api` + 隔离 PostgreSQL 18 上确认 **5 项阻断**，其中两项直接违反 A1 双人复核与 §19 首款到账/成交门槛，另有一项状态机越权与一项商机成交金额与生效版本不一致：

| 编号 | 等级 | 结论 | 摘要 |
|---|---|---|---|
| `B3-QA-01` | 高，阻断 | 未关闭 | 签署复核只校验“非合同经办人”，不校验“非登记人”；主管/协作人登记后可自复核，齐签亦只比对经办人 |
| `B3-QA-02` | 高，阻断 | 未关闭 | 首款到账条件不校验 `receipt_id` 是否存在/金额，凭一份 ready 证明即可 `ready=true` 并生效、触发商机成交 |
| `B3-QA-03` | 中高，阻断 | 未关闭 | 履约待办确认/重试不校验执行人归属，其他 `project_service` 可确认他人已领取任务；`conclusion` 可空完成（API-03-033 必填） |
| `B3-QA-04` | 中，阻断 | 未关闭 | 变更生效生成新 active 版本（如 92,000）后，`crm_opportunity.won_amount` 仍为旧值 100,000，与 `TECH.md` §15.5 定义不符 |
| `B3-QA-05` | 中，阻断 | 未关闭 | `API-03-003` 编制新版本遇到既有 `locked` 且 `sign_state=unsigned` 版本时自动 `void` 并释放报价占用，绕过主管换版 `API-03-016`/废止 `API-03-028` 的权限、处置依据与审批校验 |

另有非阻断观察 5 项（15.5）。**§19 仅 S1 合同侧可证部分通过，跨批/顺延项一律不写成通过**（15.4）。

### 15.2 已独立实测通过项与证据

环境：全新独立 PostgreSQL 18.7 集群（`/tmp/b3qa-pg`，127.0.0.1:55435；`hope_migrator`/`hope_runtime` 分离）；Rust 1.100.1（`RUSTUP_TOOLCHAIN=stable`）编译 `b3/contract` 真实 `hope-api` 与 `hope-migrate`；`b3/frontend` 工作树 Node v22.23.4/pnpm 10.12.4（CI 为 Node 24，关键计数以本地实测与 CI 记录交叉核对）；真实 Chromium `/opt/google/chrome/chrome` + `playwright-core`（`/home/trae/preview-pw`）+ 真实 `hope-api` + Vite preview + Nuxt server。独立证据归档：`/home/trae/b3-qa-evidence/`（`e2e/e2e-results.json`、26 张截图、`probes/` 日志与探针脚本/夹具 SQL）。

```text
# 1) 分支与基线
$ git rev-parse b3/contract b3/frontend b3/product
76d2d1385c29ee1b9979d1bc905e7176ef578c78
d11332e7983e49c00a1221d68426ddaa31b5f152
26b03c4cc4ace65c7aa47e35be4f8f8d177f2712
$ git merge-base --is-ancestor 1e61734 b3/contract && echo yes    # yes
$ git merge-base --is-ancestor 76d2d13 b3/frontend && echo yes    # yes
$ git merge-base --is-ancestor 26b03c4 b3/frontend && echo yes    # yes
$ git ls-remote --tags origin | wc -l                              # 0

# 2) Rust 门禁（b3/contract 76d2d13 工作树；隔离库）
$ cargo fmt --all -- --check                                      # rc=0
$ cargo clippy --workspace --all-targets --all-features -- -D warnings   # rc=0
$ cargo test --workspace --all-features -- --test-threads=4       # rc=0
# 单元 31（core 15 + contract 8 + crm 5 + iam 2 + settings 1）
# 集成 32（b1_integration 8 + b2_integration 19 + b3_integration 5）= 63 passed, 0 failed
# b3_integration 5 项：it_03_01~it_03_05 全 ok（含 it_15_04 回退、it_03_04 回退演练）

# 3) 迁移/回退独立演练（全新 hope_b3_qa，不用测试夹具）
$ hope-migrate migrate   # 连续两次均 migrations applied（幂等）
$ hope-migrate check-separation
migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0
$ psql ... 迁移后：ct_tables=12 rules_total=396 rules_ct=176 rules_cms_site=13 rules_b2=169
$ psql -f scripts/db/b3_contract_rollback.sql
DELETE 176 / ALTER TABLE / DROP TABLE ×12 / DELETE 1
$ psql ... 回退后：ct_tables_after=0 rules_total_after=220 rules_ct_after=0
rules_cms_site_after=13 rules_b2_after=169 won_col_after=0
$ hope-migrate migrate   # 重新迁移：ct_tables_remigrated=12 rules_ct_remigrated=176
# 结论：回退不误删 B1 cms_site(13) / B2(169) 规则；重迁移恢复；账号分离 violations=0。

# 4) Node 门禁（b3/frontend d11332e 工作树）
$ pnpm install --frozen-lockfile      # Done（14.7s）
$ pnpm -r typecheck                   # admin vue-tsc + web nuxi typecheck 通过 rc=0
$ pnpm -r test
# admin-web：22 文件 180 项通过；行覆盖 99.28% / 分支 93.33%
# web：16 文件 156 项通过；All files 行覆盖 86.42%
$ pnpm -r build                       # Nuxt 4 node-server + Vite 构建成功 rc=0

# 5) 真实浏览器独立复跑（b3/frontend d11332e；全新库+真实 hope-api+Vite preview+Nuxt+Chromium）
$ B3_API_BASE=http://localhost:18083 B3_UI_BASE=http://localhost:15174 B3_WEB_BASE=http://localhost:13001 \
  B3_PG_HOST=127.0.0.1 B3_PG_PORT=55435 B3_PG_DB=hope_b3_ui B3_PG_USER=trae \
  B3_PLAYWRIGHT_CORE=/home/trae/preview-pw/node_modules/playwright-core/index.mjs \
  B3_CHROME_BIN=/opt/google/chrome/chrome B3_OUT_DIR=/tmp/b3qa-e2e-out \
  node apps/admin-web/scripts/e2e-b3.mjs
# FINAL SUMMARY: scenarios=13 passed=13 failed=0; backendDefects=0
# e2e-results.json：gitCommit=d11332e7983e49c00a1221d68426ddaa31b5f152，13/13，179 断言，30 夹具，26 截图
```

4 项通过证据摘要：

1. **12 张表 / 58 接口 / 字段策略 / 门户**：`migrations/20261224001100_b3_contract.sql` 12 表字段名/类型与 DB 设计 03.01–03.12 逐表核对一致（`ct_effect_basis.claim_id` 无外键、`ct_event.history_id` 不建外键按 TECH B3-D-02/03 登记）；路由与 `records.rs`/`routes.rs` 挂载 API-03-001～058（含 12 类列表/详情 `03_0xx_FILTER/CURSOR/HIDDEN`）；真实 `it_03_05` 与 E2E S12/S11 验证默认掩码（`signer=甲**`、`parties.signers`、`facts.signer`）、自定义 `field_modes` full/masked/hidden、列表/详情一致、掩码禁回填、门户先 scope 后 field_modes（`amount hidden`、`title K**`、`contract_no` 掩码、`file_id` 掩码而 `binding_id` 明文）；独立黑盒探针（`/home/trae/b3-qa-evidence/probes/b3qa-probe.log`）：门户 scope `["body"]` 无 amount/无凭据；更新 `["body","amount","signature"]` 后返回 `amount="1000.00"`；`revoked_at` 置位后详情 `403 03_009_REVOKED`、凭据 `409 03_010_DISCLOSURE`、列表为空；未披露 404。
2. **生效幂等 / 商机成交 / 分签 / 手工赢单**：`it_03_01`、E2E S07/S09 与代码核对：`ct_event.event_key=ct_contract:{id}:effect` + 合同行锁 `FOR UPDATE`，重复生效返回 `repeated=true`，不重复商机赢单/待办/分期事件/通知；分签按同商机全部 active 版本固定额累加（100,000→120,000）；`advance_stage` 仍拒绝 `outcome='won'`（`422 02_016_WON`）；B2 手工赢单拦截有效。商机变更后金额滞后见 B3-QA-04。
3. **变更生效 / 审批消费 / If-Match**：`it_03_02`、E2E S09 与独立探针确认：变更送审携带 `sm0308-1-a03` 已通过审批单时一次性消费并进入 `signing`；`API-03-030` 同事务生成 `revision=原版+1`、`prior_id=原版`、active 新版本，原版 `replaced`，合同 `active_revision`/`ct_change.new_id` 更新；固定 100,000 + delta -8,000 → 新版本 92,000，未税 86,792.45 + 税 5,207.55 = 92,000，分期 50,000/30,000/12,000/0；重复生效 `repeated=true` 不重建版本/事件；旧版本冲突 `409 03_030_GUARD`；`ct_change` 两变更同基于 v2 后者被拒；审批单对象/动作/源版本不符、非申请人、复核人=申请人、复用均 `422` 且不消费；独立探针 If-Match：缺 `428 VERSION_REQUIRED`、旧 `412 STALE_VERSION`、当前版本进入业务校验（`422 03_020_EVIDENCE` 缺审批），全部 22 个动作/业务写函数均调用 `check_if_match(true)` 或版本校验。
4. **最小权限 / 隔离**：独立探针：纯 `org_admin` 列表 `403 FORBIDDEN`、起草 `403`；`auditor` 列表 `200`（4 条可见）、写动作 `403`、PATCH `403`；跨主体详情 `404 03_048_HIDDEN`/跨主体起草 `403`（`it_03_03`）；其他销售列表为空/详情隐藏/动作 403；客户跨企业/跨站/成员站点撤销（`it_03_03`、E2E S11：C2 不可见 C1、站点授权失效 `409 03_008_PORTAL_CONTRACT`、撤权即时移除）；路径/门户外员工会话隔离 302/401。迁移 0001/0002/0010 核对：`org_admin` 无 `*` 通配、仅模板配置 5 条；176 条 `ct_*` 规则无通配；`sales` 显式 deny 主管/核验/交付动作；`auditor` 仅读；`customer_member` 仅门户只读。

### 15.3 阻断项（复现步骤、预期、实测、影响与修复）

#### B3-QA-01（高，阻断）双人复核只校验“非经办人”，非经办人登记后可自复核；齐签同口径

- **位置**：`crates/contract/src/service.rs:1788-1794`（`check_signature` 仅 `employee == contract.owner_id` 拒绝 `approve/return`）、`:2117-2123`（齐签仅要求 `checked_by != contract.owner_id`）；`ct_party_sign` 无登记人字段，登记事件仅写 `ct_event`/审计 actor。
- **预期**：02 正式需求 §1.3、SRS §19、`PRODUCT.md` 3.4.4/6.9.1（C-A01/C-A03/C-F06）：“登记人/上传人不得复核本人提交的记录”“复核人≠登记人”“双人复核由另一名有权限人员执行”；同人 `API-03-011 decision=approve` 必须拒绝，`checked_by` 不得写成登记人；齐签也必须确认复核人不是该记录登记人。
- **实测（真实 `hope-api` + 隔离库，`b3qa-probe.log`）**：合同 A 经办人为 `qa_owner`；其主管 `qa_mgr`（`sales_manager`，非经办人，具备 `ct_version.sign`/`ct_party_sign.check`）调用 `API-03-004` 登记甲方签署件 → `200 partial`；随后**同一 `qa_mgr` 账号**调用 `API-03-011 decision=approve` → **`200 {"status":"signed","row_version":2}`**；DB `ct_party_sign.status=signed`、`checked_by=qa_mgr.employee_id`；`ct_event` 两条记录 `sign` 与 `sign_check` 的 `actor_id` 为同一账号。预期应为 `409 03_011_SIGN_STATE`/`403` 且 `checked_by IS NULL`。
- **影响**：A1 双人复核可被主管或有效协作人（具备登记权限的非经办人）单人绕过；齐签校验也接受该自复核记录，签署归档的“双人”保证失效。现有测试/E2E S06 仅用“经办人本人登记后自复核”覆盖，未覆盖“非经办人登记后自复核”。
- **复现**：全新库迁移/bootstap 后，以主管身份对下属合同调用 `POST /api/v1/staff/contract-versions/{id}/signatures`（`If-Match` 为版本 `row_version`），再以同一账号调用 `POST /api/v1/staff/signatures/{signature_id}/checks`（`decision=approve`、ready 文件、同版本 `If-Match`），均返回 200。
- **修复与复验**：在 `ct_party_sign` 记录登记人（新增列需新迁移与回退；或同事务以 `ct_event`/审计 actor 反查并锁定）；`approve/return` 同时拒绝 `employee == 登记人` 与 `employee == owner_id`；齐签读取登记人并拒绝 `checked_by == 登记人`；前端按登记人禁用复核按钮。补集成负向（主管/协作人自登记自复核、齐签拒绝）与正向（另一名复核人通过）；重跑 Rust、E2E S06（新增非经办人自复核被拒断言）。

#### B3-QA-02（高，阻断）首款到账条件未校验 `receipt_id`/金额即 `ready=true` 并可生效、触发成交

- **位置**：`crates/contract/src/service.rs:1400-1453`（`evaluate_ready`：首款条件直接取 `effective_rule.first_amount` 作为 `ct_effect_basis.amount`，只要有该 basis 行且 `got >= req` 即满足）、`:1455-1543`（`verify_evidence`：`receipt_id` 可空，`amount` 固定写规则 `first_amount`，不校验收款凭据/金额/归属）、`:2779-2784`（生效前仅调用 `evaluate_ready`）。
- **预期**：`PRODUCT.md` 6.8.1 C-N05、6.8.5 C-P01、6.8.7 §19.3 合同生效规则、02 正式需求 §1.3/§5.1：“首款到账需已认领预收款 `receipt_id`（B4 `fin_claim`，TBD-53）”；无 `receipt_id` 核验不得 `ready`，合同保持 `pending`、商机不 `won`；S1 至少应强制 `receipt_id` 存在（金额/归属/余额由 B4 夹具或后续接口校验），未满足前不得宣称首款条件通过。
- **实测（真实 `hope-api` + 隔离库）**：合同 B `legal_state=pending`、`sign_state=signed`，版本生效条件 `events=["first_payment"]`、`first_amount=50000.00`。以 `finance` 账号调用 `API-03-005` `{condition_key:"first_payment", proof_id:<ready 文件>, receipt_id:null}` → **`200 {"ready":true}`**；随后 `API-03-019` 生效 → **`200 legal_state=active`**；DB 合同 `active/1`、商机 `opp2 state=won won_amount=100000.00`。预期缺 `receipt_id` 应 `422 03_005_BASIS` 或 `ready=false` 且 `API-03-019` `409 03_019_GUARD`。现有 `it_03_01` 仅以随机 UUID 作为 `receipt_id` 走“正向”，未断言缺 `receipt_id`/无效认领时不得生效。
- **影响**：§19“已签待生效、首款尚未到账、商机未成交”核心口径失效；伪造/任意 ready 文件即可提前确认成交、生成履约待办与分期触发事实；`TECH.md` B3-D-03 称“与依据金额比对”实际未发生（amount 来自规则自身）。
- **复现**：见上；`receipt_id:null` 仍 200。
- **修复与复验**：首款条件（`is_first_payment_key`）无 `receipt_id` 时拒绝（`422 03_005_BASIS` 或 `ready=false`）；S1 不伪造 B4 校验：在 B4 `fin_claim` 就绪前将“首款到账正向”如实标为跨批未验/阻断，不得用随机 UUID 当已认领预收；补负向测试（缺 `receipt_id` → 不 ready/不生效/商机不 won）与 B4 夹具正向（有效 claim 金额/归属满足）；同步修正 `TECH.md` §15.5/B3-D-03 与 §19 验收表述。

#### B3-QA-03（中高，阻断）履约待办确认/重试未校验执行人，且 `conclusion` 可空完成

- **位置**：`crates/contract/src/service.rs:4032-4175`（`transition_job`）：`sm0311-1-a01` 校验占用（`job.owner_id` 非空且非本人则 409），但 `sm0311-1-a02/a03` 与 `sm0311-1-a07` 无 owner 校验；`a02/a03` 仅在 `evidence_ids` 为空且非 exempt 时要求 `conclusion`，带成功凭据即可空结论完成。
- **预期**：矩阵 `SM0311-1-A01/A02/A03/A07` 办理资格均为“执行人”；API-03-032/033 `conclusion` 为必填（“办理结论与依据 字符串≤1000 是”）；`PRODUCT.md` 3.4.2/5.5.2 同。
- **实测（真实 `hope-api` + 隔离库）**：`qa_proj1` 调用 `API-03-032` 领取 jobC → `200 running owner=proj1`；`qa_proj2`（另一 `project_service`，非 owner）调用 `API-03-033` `{conclusion:"", evidence_ids:[ready 文件]}` → **`200 {"state":"done","row_version":3}`**；DB job `state=done`、`owner_id` 仍为 `proj1`、`outcome` 保留 `proj1领取`。预期非执行人拒绝（`403/409 03_033_GUARD`），空 `conclusion` 拒绝（`422/409`）。
- **影响**：任一 `project_service` 员工可代他人完成/重试待办并留空办理结论；违反执行人逐对象鉴权与 API-03-033 必填契约；待办完成会解锁合同完结（025），影响履约真实性。
- **复现**：准备 pending `ct_delivery_job`，执行人 A `A01` 领取，执行人 B 携任一 ready 文件调用 `A02` 且 `conclusion=""`，返回 200。
- **修复与复验**：`a02/a03/a07` 要求 `job.owner_id == Some(employee)`（未领取/占用情形按状态返回 `409 03_033_GUARD`/`03_032_GUARD`）；`a02/a03` 强制 `conclusion` 非空 1..=1000；补负向（其他执行人、空结论）与正向测试及 E2E S08 断言。

#### B3-QA-04（中，阻断）变更生效后 `crm_opportunity.won_amount` 未随唯一 active 版本固定额重算

- **位置**：`crates/contract/src/service.rs:3699-3955`（`transition_change` 生成新版本、替代旧版、更新合同 `active_revision`，但从未重算/更新 `crm_opportunity.won_amount` 或调用 `mark_opportunity_won_by_contract`）；`apply_effect` `:2933-2954` 才按 `SUM(active.fixed_amount)` 写入；`crates/crm/src/crm.rs:2063-2119`。
- **预期**：`TECH.md` §15.5 第 1 条定义 `won_amount = 该商机下全部生效合同固定含税额之和`；02 正式需求 §1.4“变更净额…不能将新旧版本重复相加”、§19.2 减价 8,000 后合同额 92,000，关联商机成交金额应与当前生效版本一致（至少不保留旧整单 100,000）。
- **实测（真实 `hope-api` + 隔离库）**：合同 D `active_revision=1`、`v1 active 100000.00`、商机 O3 `state=won won_amount=100000.00`；`API-03-006` 提交减免 `delta=-8000.00`、`impact.line_ids=[lD]` → 审批消费送审 `signing` → `API-03-030` 生效 `200`；DB：合同 `active_revision=2`，版本 `1:replaced:100000.00, 2:active:92000.00`，`ct_change new_id=v2`，但 **`crm_opportunity.won_amount` 仍为 `100000.00`**。预期应为 `92000.00`（增项变更同理应增加）。现有 `it_03_02`/E2E S09 未断言变更后商机金额。
- **影响**：成交金额与合同生效版本脱节；减价/增补后商机与经营统计沿用旧整单额，违反“不得新旧重复相加/按净额”口径；与重放安全无关但属跨模块（合同→商机）一致性缺陷。
- **复现**：合同存在 active 版本且商机已 won，提交负差额变更并生效后查询 `crm_opportunity.won_amount`。
- **修复与复验**：`API-03-030` 生效事务内按商机重算当前全部 active 版本固定额（复用 `mark_opportunity_won_by_contract` 或等价 SQL），确保重复确认不重复累加；补正/负差额与同商机多合同（分签）组合测试；E2E S09 增商机 `won_amount` 断言。

#### B3-QA-05（中，阻断）`API-03-003` 编制新版本自动 `void` 既有 `locked` 版本，绕过换版/废止权限与凭据校验

- **位置**：`crates/contract/src/service.rs:738-782`（`create_version`：`prior.state == "locked"` 且 `contract.sign_state == "unsigned"` 时直接调用 `void_version_rows` 置 `void` 并释放 `ct_quote_use`，不要求主管角色、`reason` 处置依据 `evidence_ids`、`API-03-016` 换版或 `API-03-028` 废止审批）。
- **预期**：矩阵 `SM0302-1-A03/A04` 换版=主管+未生效且原签件依法处置；`SM0303-1-A06/A07` 废止=主管+换版且有处置依据+按原单审批条件；`PRODUCT.md` 3.4.3“编制版本仅对草稿合同或允许改版阶段”“锁定版本需先换版或废止”；代码注释自身也写“锁定送签版本需先换版或废止后再编制新版本”。
- **实测（静态+权限核对）**：`ct_contract.version` 默认授予 `sales`（`self_and_collab`）；`ct_version sm0303-1-a06/a07` 仅 `sales_manager` 且销售被显式 deny；但 `create_version` 对 `locked + unsigned` 的草稿合同直接放行并自动作废锁定版，经办销售无需主管/证据/审批即可令已审批锁定送审版作废、释放报价占用并新编草稿。与 `API-03-028` 需要证据+审批的行为不一致（可用现成模板/版本夹具复现：销售送审锁定后直接 `POST /contracts/{id}/versions` → 200，旧版 `void`）。
- **影响**：状态机与最小权限旁路；已批准锁定版本可被经办人绕过主管换版/废止流程作废并重编，审计仅留新版本创建而不补换版/废止依据；报价占用释放不受控。
- **修复与复验**：`create_version` 遇 `prior.state == "locked"` 一律 `409 03_003_GUARD`（要求先 `API-03-016` 换版或 `API-03-028` 废止，并在 `sign_state=unsigned` 时保留处置依据/主管校验）；对 `draft/review` 的自动覆盖按 A 口径在 TECH 明示；补负向测试（销售对 locked 版本编制新版本 → 409，旧版仍 locked、占用未释放）及换版/废止后正向。

### 15.4 §19 分期、例外与规则实现/顺延核对（不得把顺延写成通过）

| 范围 | 已实现并可证（S1） | 未实现/按批次顺延（不判通过） |
|---|---|---|
| §19.1 分期示例（`C-P01`） | S1 合同侧：`payment_terms` 合计=含税固定额 `422 03_003_PLAN`、`split_by_ratio` 50/30/15/5 及尾差入末期单测；生效写 `ct_event kind=installment_trigger`（生效期 50,000）与 3 条 `installment_pending`（30,000/15,000/5,000）、幂等 `notify(target=finance)` 与负责人 `desk_todo`；不写 `fin_*`/`perf_*`；`it_03_01` 断言数值与计数（实测 1 trigger/3 pending/1 notify/1 todo） | 事件 2–8 的应收/到账/核销/预收/开票/逾期（`fin_plan`/`fin_receivable`/`fin_claim`/`fin_allocation`/`fin_receipt`/`fin_invoice`）属 B4；上线/验收/质保节点由 S2/B4 触发；页面仅占位“—（B4 未接入）”。**仅判 S1 合同侧事实通过，§19.1 全表未通过** |
| §19.2 例外（`C-P02`） | ① 减价 8,000：变更仅确认差额、新版本 92,000、原版 `replaced`、不写 `fin_*`（实测/E2E S09）；② 同客户多合同独立建档/版本金额不混算（架构/夹具支持；B3 分签累加另证）；③ 新增报表：草稿变更不改 active 版本/固定额、不写 `fin_*`；④ 上线凭据重复提交：重复生效 `repeated=true`，事件/待办按唯一键不重复（实测/E2E S07） | ① B4 调减应收/反核销/可退余额/退款/发票调整；② B4 跨合同到账分配（12,000/18,000，剩 7,000）；③ S3 工单缺陷/新需求区分与 B4 额外应收；④ S2 上线确认去重与 B4 应收调整；⑤ 客户账单异议属 B4 `UI-06-10`，S1 无接口/页面，**不判通过** |
| §19.3 合同生效 | 签齐/指定日期/其他条件凭据校验；生效前 `legal_state=pending`、商机不 `won`；生效固定版次、`active_revision`、报价占用转 active、履约待办；重复生效幂等 | **首款到账条件未按门槛实现（B3-QA-02 阻断）**；首款认领/核销/财务计划 B4（TBD-53）；**本规则不通过** |
| §19.3 签署方式/客户在线确认 | 线下签署归档（电子签约拒绝 `422 03_004_SIGNATURE`）；双人复核流程名义存在（正常另一员工可复核；同人经办人自复核被拒） | **非经办人登记后自复核可绕过（B3-QA-01 阻断）**；客户在线确认无接口（TBD-40，04 禁用并提示、E2E 无确认按钮）；验收在线确认归 S2；**本规则不通过** |
| §19.3 合同与项目/验收/工单/维护权益 | 合同按明细生成 `ct_delivery_job`（唯一键幂等）；变更按差额/补充协议挂原合同不重复计整单；合同侧不伪造验收/权益结论 | 项目立项/任务/里程碑/验收 S2；工单受理/SLA/关闭/重开/评价 S3；维护权益/续费 B4；**仅 S1 合同侧边界通过，其余顺延** |
| §19.3 应收与开票/对账/退款与调整 | 合同动作不写 `fin_*`/`perf_*`（静态检索 0 写入）；生效/变更/终止仅写事实与幂等通知/待办；页面 A4 文案扫描 0 “已收款/已到账/已核销/已开票”（E2E S07/S11） | 应收/开票/对账/退款/反核销/业绩调整均属 B4；S1 页面不显示已收款。财务侧规则**未验证、不判通过** |

### 15.5 非阻断观察、残余与未测项

- **B3-QA-06（中低，非阻断，建议修复）审计明文记录签署人**：独立探针 `sys_audit` `ct_party_sign.sign` 的 `changes.after.signer="甲签署人"`（`service.rs:1331-1340`），`crates/core/src/redact.rs` 敏感键未含 `signer`；`auditor` 拥有 `sys_audit list/read`，可读明文签署人，与合同响应默认掩码 `甲**` 口径不一致。未发现口令/令牌/证件号/银行卡/联系方式明文写入。建议审计统一脱敏签署人或只落 actors/不可逆标识。
- **B3-QA-07（低，非阻断）列表分页按行鉴权前先 `LIMIT limit+1`**：`crates/contract/src/query.rs:292-340` 先取 `limit+1` 再逐行 `evaluate` 丢弃无权行，受限账号在混合可见数据下可能返回不足页/空页但 `has_more=true`（游标仍推进、不泄露数据）。建议在 SQL 加入主体/范围谓词或循环补齐后再分页；补混合权限分页测试。
- **B3-QA-08（低，非阻断，口径差异）屏蔽金额保留首尾数字**：`crates/contract/src/mask.rs:46-50` 对 `fixed_amount` 掩码输出 `9***0`/`1***0`，与 `PRODUCT.md` 6.8.4 `C-M01`“不显示位数”字面不一致（`TECH.md` B3-D-16 已登记“保留首尾”）。未泄露完整值；需 02/03 统一文档或改为固定 `***`。
- **B3-QA-09（低，非阻断）模板状态历史未落 `ct_event`/`sys_state_history`**：`transition_template`（`service.rs:1914-1998`）仅写 `sys_audit` 并回传 `history_id`，无 `ct_event`；`sys_state_history` 未建（TECH B3-D-02 登记）。`C-N02` 期望 `sys_state_history` 记录 A01/A02，后续建表时需补映射或明确以审计为唯一轨迹。
- **B3-QA-10（低，非阻断）04 联调证据可追溯性与可复现性**：共享 `/home/trae/b3-frontend-evidence/e2e-results.json` 记 `gitCommit=7171c0b`，但 `7171c0b` 脚本仅 148 个 `t.check`，179 条断言与 `ea1fffd` 一致；`ea1fffd` 同时改了 `apps/web/app/pages/portal/contracts/[id].vue`、`apps/web/shared/utils/contract-portal.ts` 两处生产代码与 e2e 脚本，故 `gitCommit` 不能证明执行树；独立复跑在本轮 `d11332e` 干净工作树 13/13、179 断言通过（证据 `/home/trae/b3-qa-evidence/e2e/`）。另：脚本在 127.0.0.1 下 Playwright APIRequestContext 对 `Secure` Cookie 不发（`set-cookie` 带 `Secure`），本轮以 `localhost` 三基址复跑全过；`B3_PLAYWRIGHT_CORE` 指向目录会因辅助函数直接 `import` 目录报 `ERR_UNSUPPORTED_DIR_IMPORT`（应指向 `index.mjs`）。建议 04 固化干净提交号、三基址同 host、环境变量说明与默认路径。
- **残余边界（随 04/03 登记，不阻断本结论）**：客户在线确认合同无接口（TBD-40，04 禁用并提示、E2E 验证无确认/拒签按钮）；电签未启用；`API-15-010` 客户下载属 B6；披露收回无 HTTP 接口（TBD-49，04 禁用、后端撤权即时生效）；`ct_member` 写入口未提供；审批中心 B5 创建/决定接口未提供（本批以 `wf_instance` 夹具验证消费侧）；`ct_version` 版本列表投影不含 `fixed_amount/parties`（按契约仅详情携带）。
- **未测/限制**：按指令未做压测；未做动态渗透、性能/备份恢复/离线安装；本地 Node 22 与 CI Node 24 不同，Node 关键计数以本地实测与 04 CI 记录交叉核对；真实浏览器证据为本轮独立复跑（`/home/trae/b3-qa-evidence/e2e/`），未覆盖 04 共享目录。

### 15.6 最小修复集、复验条件与状态建议

**最小修复集（仅以下 5 项阻断关闭后方可复验；不改范围）**：
1. `B3-QA-01`：签署复核绑定登记人并拒绝自复核（主管/协作人/经办人），齐签同步校验登记人；前端按登记人禁用；新增正负向测试与 E2E S06 断言。
2. `B3-QA-02`：首款条件缺 `receipt_id` 不得 `ready`/生效；B4 未提供前首款正向如实标阻断/夹具待验，不以随机 UUID 当已认领预收；补负向与 B4 夹具正向；修正 TECH §15.5/B3-D-03、§19.3 表述。
3. `B3-QA-03`：履约待办 A02/A03/A07 校验 `owner_id==执行人`，A02/A03 强制 `conclusion` 非空；补负向/正向测试与 E2E S08。
4. `B3-QA-04`：变更生效同事务重算商机 `won_amount`（正/负差额、分签多合同、重复确认幂等）；补集成测试与 E2E S09 断言。
5. `B3-QA-05`：`create_version` 不得自动作废 `locked` 版本，统一要求 `API-03-016`/`API-03-028` 主管/证据/审批路径；补负向测试。
6. 非阻断项随修复一并处理/登记：B3-QA-06 审计签署人脱敏、B3-QA-07 分页可见性、B3-QA-08 掩码口径与文档统一、B3-QA-09 模板历史轨迹、B3-QA-10 04 证据提交号与复跑说明；同步更新 `TECH.md`/`PRODUCT.md`/`PROGRESS.md`（不由本轮验收人改实现/契约/台账状态）。

**复验条件**：
1. `b3/contract`、`b3/frontend`、`b3/product` 提交上述修复并在三分支分别回填本记录与复验结论；CI 四任务（文档/Rust/迁移分离/Node）`success`。
2. 本地独立复跑：`cargo fmt --check`、`clippy -D warnings`、`cargo test --workspace --all-features` 全绿（63 + 新增）；迁移两次幂等与 `b3_contract_rollback.sql` 演练继续断言 B1 `cms_site=13`/B2 规则不变；`pnpm -r typecheck/test/build` 通过；真实浏览器 E2E 在最终干净提交上 13/13（扩充 S06/S07/S08/S09 与新增版本旁路断言）并保存可核验 JSON/截图。
3. 复验时逐项重跑本文件 15.3 的 5 个探针场景，确认拒绝码/状态与 DB 不变；并保持 15.2 全部已通过项无回归；`§19.1/19.2/19.3` 表按实测更新，跨批/顺延项继续不得写成通过。
4. 未获负责人另行批准前：不得合并 `main`、不得打 tag、不得部署/生产操作、不得压测；复验通过前 `docs/PROGRESS.md` B3 S1 保持「待验收」，不得转「已验收」。

**当前状态建议**：B3 S1「待验收」保持；**不通过，不可转「已验收」**。本记录随本轮提交单独追加于 `b3/contract`、`b3/frontend`、`b3/product` 三处 `docs/QUALITY.md`（不改实现代码）。

---

## 16 B3 S1 模块 03 合同管理独立复验（通过：5 项阻断全部关闭，可转「已验收」）

> 复验日期：2026-12-25 13:35（北京时间）
> 复验人：助理（按负责人本轮授权独立复验；只读审查实现，仅在三分支追加本节 `QUALITY.md`）
> 复验对象：`b3/contract`=`9a0253b`（修复 `6dc6532`，迁移 0012；含上轮 `5e7c0a6`）、`b3/frontend`=`93c5764`（实现/脚本 `a29421b`，合并 `9a0253b`；含上轮 `60ec55f`）、`b3/product`=`07d8133`（本轮追加复验记录后另提交）。CI 实测核验：`51725356567`（`6dc6532`）、`51725766484`（`9a0253b`）、`51730090932`（`a29421b`）、`51730611240`（`93c5764`）均 `completed/success`；提交血缘 `6dc6532→9a0253b→93c5764`、`a29421b→93c5764` 已核。未合并 main、无 tag、未部署、未压测。

### 16.1 复验结论

**通过。上轮 5 项阻断（`B3-QA-01`～`B3-QA-05`）全部关闭，上轮非阻断观察（`B3-QA-06`～`B3-QA-10`）均已修复/有证据关闭，既有通过项无回归。S1 范围内可转「已验收」。**

- 依据：独立隔离 PostgreSQL 18.7 + 真实 `hope-api`（由 `9a0253b` 重建）重跑 5 个阻断探针全部符合预期；Rust 64 项（单元 31 + 集成 33，`b3_integration` 6 项含 `it_03_06`）全过；前端 typecheck/test/build 全过（admin 22 文件 186 项、web 16 文件 156 项）；全新库真实 Chromium 独立复跑 E2E **13/13、223 断言、30 截图、`gitDirty=false`**；迁移/回退演练不误删 B1/B2 规则；`ct_party_sign` 审计与响应均无签署人明文。
- 边界：**可转已验收的是 B3 S1 合同侧范围**。B4 真实 `fin_claim` 认领链路仍跨批未验（本轮及 `it_03_06` 仅在隔离库临时建 `fin_claim` 夹具验证门槛，测试后/探针库为临时夹具，不构成 B4 验收）；`§19.1` 事件 2–8、`§19.2` 财务/工单例外、`§19.3` 财务/验收/工单/维护规则仍按 B4/S2/S3 顺延，不写成通过；客户在线确认（TBD-40）、披露收回接口（TBD-49）、电签、B5 审批中心创建/决定、B6 客户下载仍未实现/跨批，不算通过。
- 状态建议：由 03/04 在收到本复验后按团队流程将 `docs/PROGRESS.md` B3 S1 行由「待验收」转「已验收」并回填本提交；对外发布/合并 main/打 tag 仍须负责人逐次另批。

### 16.2 独立复验命令与实测

环境：重建全新隔离 PG18 集群（`/tmp/b3qa-pg`，127.0.0.1:55435；`hope_migrator`/`hope_runtime` 分离）；Rust 1.100.1（`RUSTUP_TOOLCHAIN=stable`）重新编译 `hope-migrate`/`hope-api`；`b3/frontend` Node v22.23.4/pnpm 10.12.4；真实 Chromium `/opt/google/chrome/chrome` + `playwright-core`；复验产物归档 `/home/trae/b3-qa-evidence/reverify2/`（`b3qa-probe2.log`、`b3qa_probe2.py`、`b3qa-rust-gates2.log`、`b3qa-node-gates2.log`、`e2e/e2e-results.json`、30 张截图）。

```text
# 1) 分支/提交/CI（实测）
$ git fetch origin 'refs/heads/b3/*:refs/remotes/origin/b3/*'
$ git rev-parse --short origin/b3/contract origin/b3/frontend origin/b3/product
9a0253b 93c5764 07d8133
$ gh api .../actions/runs/<id> --jq '.head_branch,.head_sha[0:7],.status,.conclusion'
51725356567 b3/contract 6dc6532 completed success
51725766484 b3/contract 9a0253b completed success
51730090932 b3/frontend a29421b completed success
51730611240 b3/frontend 93c5764 completed success
$ git diff --stat a29421b..93c5764   # 仅 docs/PROGRESS.md（2 行），前端实现/脚本与 a29421b 一致

# 2) Rust 门禁（9a0253b 工作树，隔离库）
$ cargo fmt --all -- --check                                    # rc=0
$ cargo clippy --workspace --all-targets --all-features -- -D warnings   # rc=0
$ cargo test --workspace --all-features -- --test-threads=4     # rc=0
# b1_integration 8 + b2_integration 19 + b3_integration 6 = 33 集成
# 单元 31（core 15 + contract 8 + crm 5 + iam 2 + settings 1）= 64 passed, 0 failed
# b3_integration 6 项：it_03_01..it_03_06（含首款门槛/ B4 临时夹具正向、登记人自复核/齐签模拟篡改、变更重算、锁定编制 409）

# 3) 迁移/回退复测（全新 hope_b3_qa，含 0012）
$ hope-migrate migrate          # 连续两次：migrations applied（幂等）
$ hope-migrate check-separation
migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0 / account separation ok
迁移后：ct_tables=12 rules_total=396 rules_ct=176 rules_cms_site=13 rules_b2=169
        registered_by 列=1 ct_event.template_id 列=1
$ psql -f scripts/db/b3_contract_rollback.sql
回退后：ct_tables_after=0 rules_total_after=220 rules_ct_after=0 rules_cms_site_after=13
        rules_b2_after=169 won_col_after=0 mig_0012_left=0
$ hope-migrate migrate          # 重迁移：ct_tables_re=12 registered_by_re=1 0012_re=1
# 结论：回退不误删 B1 cms_site(13)/B2 规则(169)及数据；0011+0012 可完整回退与重放。

# 4) 前端门禁（93c5764 工作树）
$ pnpm install --frozen-lockfile   # Done 15.1s
$ pnpm -r typecheck                # admin vue-tsc + web nuxi typecheck rc=0
$ pnpm -r test
# admin-web 22 文件 186 项通过（行 99.30% / 分支 93.26%）
# web 16 文件 156 项通过（All files 行 86.42%）
$ pnpm -r build                    # Nuxt 4 node-server + Vite 构建成功 rc=0

# 5) 真实浏览器独立复跑（全新 hope_b3_ui2 + 真实 hope-api + Vite preview + Nuxt + Chromium；93c5764 干净树）
$ B3_API_BASE=http://localhost:18083 B3_UI_BASE=http://localhost:15174 B3_WEB_BASE=http://localhost:13001 \
  B3_PG_HOST=127.0.0.1 B3_PG_PORT=55435 B3_PG_DB=hope_b3_ui2 B3_PG_USER=trae \
  B3_PLAYWRIGHT_CORE=/home/trae/preview-pw/node_modules/playwright-core/index.mjs \
  B3_CHROME_BIN=/opt/google/chrome/chrome B3_OUT_DIR=/tmp/b3qa-e2e2-out B3_EVIDENCE_DIR=/tmp/b3qa-e2e2-evidence \
  GIT_BRANCH=b3/frontend node apps/admin-web/scripts/e2e-b3.mjs
# FINAL SUMMARY: scenarios=13 passed=13 failed=0; backendDefects=0
# e2e-results.json：gitCommit=93c5764236d2d88ed6afb55f47389eba01716cad、gitDirty=false、
# 13/13、223 断言、30 截图；S01..S13 全 PASS。

# 6) 04 共享证据核对（未修改共享目录）
# /home/trae/b3-frontend-evidence/e2e-results.json：
# gitCommit=a29421b1757422d7763b58615b918bc054efd39a、gitDirty=false、13/13、223 断言、30 截图；
# 与实现/脚本提交 a29421b 一致；本地独立复跑在 93c5764（仅 docs 差异）得到同计数 13/13/223/30。
```

### 16.3 五项阻断关闭证据（真实 `hope-api` 黑盒探针，隔离库 `hope_b3_probe2`）

> 命令：`DATABASE_URL=...hope_b3_probe2 API_BIND=127.0.0.1:18085 hope-api` 启动真实服务，执行 `/home/trae/b3-qa-evidence/reverify2/b3qa_probe2.py`（日志见同目录 `b3qa-probe2.log`）。夹具：`HT-QA-A-001`（draft/locked v1/经办人 owner）、`qa_mgr`（主管、owner 上级）、`qa_mgr2`（另一主管）、`HT-QA-B-001`（pending/signed，首款 50,000）、`HT-QA-C-001`（active + pending 待办 jobC，执行人 proj1/proj2）、`HT-QA-D-001`（active 100,000，商机 O3 won/100000.00）、报价占用 `ct_quote_use=reserved`。

| 编号 | 复现步骤（命令/请求） | 预期 | 实测 | 结论 |
|---|---|---|---|---|
| `B3-QA-01` 自复核/登记人 | ① `qa_mgr`（非经办人）`POST /contract-versions/{vA}/signatures`（登记甲方，`If-Match:1`）；② 同一 `qa_mgr` `POST /signatures/{sid}/checks` `decision=approve`；③ 查 DB；④ 将 owner 上级改 `qa_mgr2` 后 `qa_mgr2` 复核；⑤ 查 `sys_audit` 与签署详情 | ① 200 且 `registered_by=qa_mgr`；② 409 `03_011_SIGN_STATE` 且 `checked_by IS NULL`；④ 200 且 `checked_by=qa_mgr2≠registered_by`；齐签若复核人=登记人应 `03_015_GUARD`；审计 `signer=甲**`、无明文 | ① 200 `partial`、DB `registered_by=qa_mgr`；② **409 `03_011_SIGN_STATE`**，DB `status=signed, checked_by=NULL, registered_by=qa_mgr`；④ **200**，DB `checked_by=qa_mgr2`、`registered_by=qa_mgr`；⑤ 审计 `after.signer="甲**"`、`AUDIT_CONTAINS_PLAINTEXT=false`，详情 `signer="甲**"`；Rust `it_03_01` 模拟 `checked_by=registered_by` 齐签返回 `409 03_015_GUARD`；E2E S06 37 断言通过 | **关闭** |
| `B3-QA-02` 首款门槛 | ① `qa_fin` 对 `vB` `POST /evidence` `condition_key=first_payment, receipt_id=null`；② 随机 `receipt_id`（无 `fin_claim` 表）；③ `POST /actions/ct-contract/{cB}/sm0302-2-a03`；④ 隔离库临时建 `fin_claim` 夹具表，依次提交金额不足 40,000、状态 pending、归属客户不符、归属合同不符（指向 cC）、不存在 UUID；⑤ 合法 approved/50,000/归属 cB+客户 → 再撤销认领后尝试生效 → 恢复后生效 → 重复生效 | ①②④ 均 422 `03_005_BASIS` 且不写 `ct_effect_basis`；③ 409 `03_019_GUARD`，合同 pending、商机 open/`won_amount NULL`；⑤ 合法 200 `ready=true`、依据写 `claim_id` 与 `50000.00`；撤销后生效 409 且仍 pending/open；恢复后 200 active、商机 won/100000.00；重复 `repeated=true` 不再累加 | ① **422 `03_005_BASIS`**；② **422 `03_005_BASIS`**；basis=0；③ **409 `03_019_GUARD`**，DB `cB=pending|NULL`、`opp2=open|NULL`；④ 5 个坏认领**全部 422 `03_005_BASIS`**、basis 仍 0、生效再 409；⑤ 合法认领 **200 `ready=true`**，basis=`claim_ok|50000.00`；撤销后 **409 `03_019_GUARD`**（cB pending、opp2 open）；恢复后 **200 active/1、opp2 won/100000.00**；重复 **200 `repeated=true`**、opp2 仍 `100000.00`；E2E S06 含 UI 禁用/阻断及 B4 夹具正向 | **关闭（S1 门槛）**；B4 真实 `fin_claim` 链路跨批未验，不写成通过 |
| `B3-QA-03` 待办归属/空结论 | ① `qa_proj1` `A01` `conclusion=""`；② `A01` 带结论领取；③ `qa_proj2` `A02` 带结论+凭据；④ `qa_proj1` `A02` `conclusion=""`+凭据；⑤ 查 DB；⑥ `qa_proj1` 合法 `A02`；⑦ DB 置 `failed` 后 `qa_proj2` `A07`，再 `qa_proj1` `A07` | ① 409；② 200 running owner=proj1；③ 409 `03_033_GUARD`；④ 409 `03_033_GUARD`；任务仍 running/owner=proj1/outcome 不变；⑥ 200 done、outcome=结论；⑦ 他人 409 `03_034_GUARD`、本人 200 pending | ① **409 `03_032_GUARD`**；② **200 running**；③ **409 `03_033_GUARD`**；④ **409 `03_033_GUARD`**，DB `running|proj1|proj1领取`；⑥ **200 done**，DB `done|已上线验收`；⑦ 他人 **409 `03_034_GUARD`**、本人 **200 pending**；E2E S08 18 断言通过 | **关闭** |
| `B3-QA-04` 变更后商机成交额 | `qa_owner` `POST /versions/{vD}/changes`（减免 `-8000.00`，impact line lD）→ `wf_instance approved` → `qa_owner` `sm0308-1-a01` 消费审批送审 → `qa_fin` `sm0308-1-a04` 生效 → 查合同/版本/变更/商机 → 新幂等键再次 `a04`（当前 `If-Match`） | 新版本 rev2 active 92,000、rev1 `replaced`、`active_revision=2`、`ct_change.new_id` 指向 rev2；`crm_opportunity.won_amount=92000.00`；重复 `repeated=true`，不再建版本/不改金额，`won_amount` 仍 92,000.00 | 合同 `2|active`；版本 `1:replaced:100000.00,2:active:92000.00`；变更 `active|new=v2|rv3`；**opp3 `won|92000.00`**；重复 **200 `repeated=true`**，版本仍 2 条、opp3 仍 **`92000.00`**；E2E S09 断言同值并通过 | **关闭** |
| `B3-QA-05` 锁定版本编制 | `qa_owner` 对合同 A（draft，vA `locked`，含 `ct_line lA` 与 `ct_quote_use reserved`）`POST /contracts/{cA}/versions`（合法明细体，`If-Match:1`）；查 vA/版本数/占用；E2E S09 经主管审批+处置依据 `A07` 废止后再编制 | 409 `03_003_GUARD`；vA 仍 `locked`、版本数仍 1、报价占用仍 `reserved` 且 `released_at IS NULL`；废止后编制 rev2 draft 成功 | **409 `03_003_GUARD`**；DB `vA=locked|1`、`versions=1`、`quote_use=reserved|NULL`；E2E S09 验证审批废止后新版本 rev2 draft 且原版 `void` | **关闭** |

### 16.4 非阻断观察关闭、回归与残余

- **`B3-QA-06` 审计脱敏（关闭）**：真实探针 `sys_audit` 的 `ct_party_sign` 登记记录 `after.signer="甲**"`，全库审计检查 `changes` 不含明文“甲签署人”（`AUDIT_CONTAINS_PLAINTEXT=false`）；签署详情默认掩码 `signer="甲**"`。
- **`B3-QA-07` 受限分页（关闭）**：Rust `it_03_05` 与 E2E S09 新断言（插入 25 条 owner 不可见合同且排序靠前，owner `limit=2` 首批仍返回 2 条可见项、`has_more=true`、无空页、游标链完整、不泄露不可见项）。
- **`B3-QA-08` 掩码金额（关闭）**：`crates/contract/src/mask.rs` 数值类字段固定输出 `***`；单测更新；E2E S09/S12 验证 `fixed_amount/net_amount/tax` 为 `***`，不显示位数。
- **`B3-QA-09` 模板事件（关闭）**：迁移 0012 允许 `ct_event.version_id NULL`、新增 `template_id`、维度 `template` 与主体检查；`transition_template` 写 `template_activate/template_deactivate` 并关联审计 `history_id`；Rust `it_03_05` 断言 `ct_event WHERE template_id=... AND kind='template_activate'`；E2E S01 通过；独立迁移演练确认列存在、回退随 0011/0012 移除且可重放。
- **`B3-QA-10` 证据可复现（关闭）**：04 共享证据 `gitCommit=a29421b`、`gitDirty=false`、13/13、223 断言、30 截图，`a29421b..93c5764` 仅 `docs/PROGRESS.md`；本轮在 `93c5764` 干净树独立复跑同得 13/13、223、30、`gitDirty=false`。环境注意：本机 `playwright-core` 在 `http://127.0.0.1` 下对 `Secure` Cookie 直连 APIRequestContext 不发送，故复跑统一使用 `http://localhost` 三基址（与上轮说明一致）；不影响页面/接口结论。
- **既有通过项回归（全过）**：
  - 权限/隔离：纯 `org_admin` 列表 `403 FORBIDDEN`；`auditor` 列表 `200`、写动作 `403 FORBIDDEN`；E2E S02/S13 跨主体/只读/跨站通过。
  - If-Match：`qa_mgr2` 对 active 合同 `sm0302-2-a04` 缺 `If-Match` → `428 VERSION_REQUIRED`、旧版 `999` → `412 STALE_VERSION`、当前版本 → `422 03_020_EVIDENCE`（进入业务校验，与预期一致）。
  - 客户门户：授权 `scope=["body"]` 列表可见、详情仅 `title/revision` 无 `amount`；更新 `["body","amount","signature"]` 后详情 `amount=1000.00`；`revoked_at` 置位后详情 `403 03_009_REVOKED`、凭据 `409 03_010_DISCLOSURE`、列表空。
  - 其余：Rust 64 项覆盖生效幂等/分签累加/B2 手工赢单拦截/审批消费与复用拒绝/变更版次差额/字段策略/门户撤权/回退；E2E S03–S13 全过（含 S07 428 刷新、S10 scope 白名单、S11 no-store/跨站/撤权、S12 显式 full/masked/hidden 与禁回填、S13 终止/换版/作废）。
- **残余（跨批/未做，继续不判通过）**：B4 真实 `fin_claim`/应收/核销/预收/开票/对账/退款/业绩及 §19.1 事件 2–8、§19.2 财务例外、§19.3 财务/验收/工单/维护规则；S2 项目验收；S3 工单；B5 审批中心；B6 客户下载；客户在线确认 TBD-40 与披露收回接口 TBD-49 按产品口径禁用；电签未启用；压测按指令未做；未做部署/生产/备份恢复。

### 16.5 复验后建议与约束

1. **可转「已验收」**：建议 03/04 在 `docs/PROGRESS.md` 将 B3 S1 行由「待验收」转「已验收」，回填三处本复验记录提交哈希与本轮 CI/证据，保持 §19 顺延项明确标注未验（不得写成通过）。
2. 本轮 QUALITY 复验记录已分别追加并单独提交于 `b3/contract`、`b3/frontend`、`b3/product` 三分支（不改实现、迁移、契约与 PROGRESS 状态；PROGRESS 状态流转由台账负责人按规范完成）。
3. 未获负责人另行批准前：不合并 `main`、不打 tag、不部署、不压测；B4 接入真实 `fin_claim` 后须按 `PRODUCT.md` C-N05/§19.3 对首款正向链路再做独立验收，不能以本轮临时夹具替代。

---

## 17 B3 S2 模块 04 项目交付独立质量验收（不通过，4 项阻断；不可转「已验收」）

> 验收日期：2026-12-25（北京时间）
> 验收人：助理（按负责人授权独立质量验收；只读审查实现，仅在三分支追加本节 `QUALITY.md`）
> 验收基线：`b3/project-frontend`=`10dfb6c`（合并 `b3/contract d7554f8`、`b3/frontend f97ec9f`、`b3/product de94e10`；后端未改，实现 `b3/project 3a42c9b`+`487e783`；本分支 `10dfb6c` 相对 `3b0dd80` 仅 `docs/PROGRESS.md` 10 行）。CI `51736739526`（`3b0dd80`）、`51737340353`（`10dfb6c`）经 `gh api` 核验均 `completed/success` 四任务；未合并 main、无 tag、未部署、未压测。
> 验收依据：02 正式需求 §2/§5、SRS §19、数据库详细设计 04.01–04.18（含 SM04 状态机表）、API 详细设计 API-04-001～094、系统页面交互 UI-04-01～11、`TECH.md` §16、`PROJECT.md` D-011；`PRODUCT.md` 当前仅有 S1 3.4/5.5/6.8，**无模块 04 的 3.5/5.x/6.x 补充**（见 17.5）。压测按指令未做。
> 记录分支：本节分别追加于 `b3/project`、`b3/project-frontend`、`b3/product`（`b3/project` 的 QUALITY 基线停在 §14，节号统一用 §17 便于三分支检索）。

### 17.1 结论

**不通过，不可转「已验收」；`docs/PROGRESS.md` S2 后端与前端行保持「待验收」。** 主体能力经独立复测通过：18 张 `pm_*` 表、94 个接口、9 个持久状态机+5 派生视图、170 条最小权限规则落地；迁移/回退不误删 B1/B2/B3；Rust 75、前端 admin 210 / web 173、独立 S2 E2E 9/9（175 断言/25 截图）、独立 S1 回归 13/13（223 断言/30 截图）全过；CT-05 一次性消费与权重、CT-06 多项目共用节点仅触发一次、回退/撤销调整事实不删原记录、只写事实不建 `fin_*`、If-Match 428/412、幂等首响应快照、审批/复核负向均验证通过。但独立黑盒探针与代码复核确认 **4 项阻断**：

| 编号 | 等级 | 结论 | 摘要 |
|---|---|---|---|
| `B3-S2-QA-01` | 高，阻断 | 未关闭 | 发起验收冻结“授权验收人”时未过滤 `acceptance` 披露 scope；门户查看/确认在 `reviewer_id` 命中时跳过 scope 复核，仅具 `progress` 权限的客户成员被选为验收人并成功在线通过验收 |
| `B3-S2-QA-02` | 高，阻断 | 未关闭 | `API-04-025` 线下补签路径（pending+线下凭据+独立复核人）将验收置 `passed`、项目置 `accepted`，但未调用验收节点评估：不写 `pm_node:acceptance:*:passed`，不触发 CT-06 验收分期事实/财务通知/待办 |
| `B3-S2-QA-03` | 中高，阻断 | 未关闭 | `project_service` 的 `sm0401-1-a05/a07/a08/a09`（验收人/交付主管动作）授为 `all_authorized`，非项目成员的其他 `project_service` 可对任意同主体项目执行通过/暂停/复工/终止；独立探针 `pm2` 对非成员项目执行终止返回 200 `ended` |
| `B3-S2-QA-04` | 中，阻断 | 未关闭 | 合同变更生效生成新版本/新 `ct_line` UUID，而项目 `pm_scope.line_id` 仍指向旧版本标的；`scoped_projects` 按当前生效版本 `line_id` 过滤、履约待办完成按旧 `line_id` 查 `ct_line`，导致合同变更后既有项目不再参与 CT-06 触发、履约待办无法收口（静态代码路径确认，S2 无 `stable_key` 映射） |

另有非阻断观察 6 项（17.5）。**§19 仅 S2 可测合同/项目侧部分通过，S2 自身两处缺口与 B4/S3/B5/B6 顺延项均不得写成通过**（17.4）。

### 17.2 独立复验命令与实测

环境：全新隔离 PG18 集群（`/tmp/b3s2-pg`，127.0.0.1:55437；`hope_migrator`/`hope_runtime` 独立）；Rust 1.100.1 stable 重建 `hope-api`/`hope-migrate`；`b3/project-frontend 10dfb6c` 工作树 Node v22.23.4/pnpm 10.12.4；真实 Chromium `/opt/google/chrome/chrome` + `playwright-core`。独立证据归档 `/home/trae/b3-qa-evidence/s2-reverify/`（`probes/b3s2-probe.log`+脚本+夹具、`probes/b3s2-rust-gates.log`、`probes/b3s2-node-gates.log`、`s2-e2e/e2e-results.json`+25 截图、`s1-regression/e2e-results.json`+30 截图）。

```text
# 1) 分支/CI
$ git rev-parse --short b3/project b3/project-frontend b3/product
487e783 10dfb6c de94e10
$ git merge-base --is-ancestor 3a42c9b b3/project-frontend && echo yes   # yes（后端实现已并入）
$ git diff --stat 3b0dd80..10dfb6c                                       # 仅 docs/PROGRESS.md（10 行）
$ gh api .../actions/runs/51736739526、51737340353                       # success / 四任务 success

# 2) Rust 门禁（10dfb6c 工作树）
$ cargo fmt --all -- --check                                             # rc=0
$ cargo clippy --workspace --all-targets --all-features -- -D warnings   # rc=0
$ cargo build --workspace --all-targets                                  # rc=0
$ cargo test --workspace --all-features -- --test-threads=4              # rc=0
# 集成 39：b1 8 / b2 19 / b3 6 / b3_project 6；单元 36：core 15 / contract 10 / crm 5 / iam 2 / settings 1 / delivery 3
# 合计 75 passed, 0 failed；b3_project 6 项含 it_04_01..it_04_06（含 it_04_06 回退）

# 3) 迁移/回退独立演练（全新 hope_b3s2_drill，13 个迁移文件：0001–0010 + 0011 + 20261224001200 项目 + 20261225001200 复核绑定）
$ hope-migrate migrate ×2                                   # 两次 migrations applied（幂等）
$ hope-migrate check-separation                              # violations=0 / account separation ok
迁移后：tables_total=124 pm_tables=18 ct_tables=12 rules_total=566 rules_pm=170 rules_ct=176
        rules_cms_site=13 rules_b2=169
$ psql -f scripts/db/b3_project_rollback.sql
回退后：pm_tables_after=0 rules_total_after=396 rules_pm_after=0 rules_ct_after=176
        rules_cms_site_after=13 rules_b2_after=169 ct_tables_after=12
        won_col_after=1 registered_by_after=1 mig_project_left=0
$ hope-migrate migrate                                      # 重新迁移：pm_tables_re=18 rules_pm_re=170 tables_total_re=124
# 结论：0011/0012 顺序与幂等正常；项目回退仅删 18 表/170 规则，不误删 B1/B2/B3 表与规则及 0012 复核绑定列。

# 4) 前端门禁（10dfb6c）
$ pnpm install --frozen-lockfile           # Done 15.1s
$ pnpm -r typecheck                        # rc=0
$ pnpm -r test
# admin-web：25 文件 210 项通过（行 99.48% / 分支 92.72%）
# web：18 文件 173 项通过（All files 行 87.64%）
$ pnpm -r build                            # Nuxt 4 + Vite 构建成功 rc=0

# 5) 真实浏览器独立复跑（全新库 + 真实 hope-api + Vite preview + Nuxt + Chromium；10dfb6c 干净树）
# S2 9 场景（apps/admin-web/scripts/e2e-b3-project.mjs）：
FINAL SUMMARY: scenarios=9 passed=9 failed=0; backendDefects=0
# e2e-results.json：gitCommit=10dfb6c…，9/9、175 断言、36 夹具、25 截图；S01..S09 全 PASS
# S1 回归 13 场景（apps/admin-web/scripts/e2e-b3.mjs，独立库）：
FINAL SUMMARY: scenarios=13 passed=13 failed=0; backendDefects=0
# e2e-results.json：gitCommit=10dfb6c…、gitDirty=false、13/13、223 断言、30 截图；S01..S13 全 PASS
```

**通过项摘要（独立实测+测试/E2E 交叉）**：

1. **契约落地**：18 张 `pm_*` 表与 DB 设计 04.01–04.18 字段/CHECK/唯一键一致（跨批 5 个 FK 按 TECH B3-D-17 仅保留 UUID 列登记）；18 类记录 list/detail 路由与 94 条权限目录（`API-04-001～094`；17 条编号格式见 17.5）；9 个持久状态机定义与正式 SM04 动作矩阵逐边一致（`state.rs`），5 个派生视图按 TECH B3-D-21/22/23 从字段派生；170 条 `pm_*` 规则均为显式动作、无 `*` 通配；`org_admin` 仅 `pm_template` 5 动作，`sales`/`sales_manager`/`finance`/`auditor` 只读范围符合表 16.6，`customer_member` 仅门户 6 动作。
2. **合同衔接（CT-05/CT-06/待办）**：独立 E2E S02/S04/S06/S07/S09 + 库断言：合同生效 `ct_delivery_job(action=project)` 立项领取 `pending→running`、超额 `409 04_001_SCOPE_BALANCE`；CT-05 提前开工审批 `ct_contract/sm0302-3-a01` 一次消费（E2E 库 `consumed=true`、`early_limit` 保留 snapshot），复用拒绝，开工 `facts` 含合同状态/首付要求/例外批准/权重，合同保持 `pending`、不确认成交；CT-06 两项目共用上线/验收节点仅在第二项目满足时写 `ct_installment_trigger` 一次（E2E 库验收条款 3 仅 1 条 trigger），回退/撤销写 `installment_adjust`+`ct_na` 通知且原 trigger/notify 保留（2 条 adjust），`fin_*` 表数量 0；质保/生效期次仅保留/由 S1 处理，不自动触发。
3. **验收/门户/幂等/权限其余**：E2E S07/S08/S11/S12 + Rust it_04_04：客户逐项缺项/退回无原因 `422 04_014_INCOMPLETE`、轮次冻结、逾期保持 pending 不自动通过、在线通过只落 `passed` 不自动置项目 `accepted`；线下凭据缺 `verified_by`/`verified_by=项目经理` 拒 422、独立复核人通过；供应商变更确认/退回/重算排期；跨企业/非成员/站点撤销/员工 token 访问门户拒绝；字段策略默认掩码/显式 hidden/masked/禁回填 0 PATCH；JS 全页财务禁词扫描 0；If-Match 缺失 428/旧 412；资料修改与动作幂等首响应快照；审批单对象/动作/源版本/复核人负向与一次性消费、重复验收拒绝由 Rust 6 项集成与 E2E S02/S04/S05/S07 覆盖通过；S1 13/13 回归独立通过（首款门槛、锁定版 409、登记人自复核拒）。

### 17.3 阻断项（复现步骤、预期、实测、等级与修复）

#### B3-S2-QA-01（高，阻断）客户验收“授权验收人/门户确认”绕过 `pm_member.rights` 披露 scope

- **位置**：`crates/delivery/src/service.rs:1778-1799`（`create_acceptance` 冻结 `reviewer_id` 只筛“项目客户成员+成员 active”，不筛 `pm_member.rights` 是否含 `acceptance`）；`crates/delivery/src/portal.rs:367-373`（`portal_acceptance_view`：`reviewer_id Some(r) => r == member_id`，命中即不查 scope）；`crates/delivery/src/portal.rs:539-545`（`portal_decide` 同）。
- **预期**：02 正式需求 §2.2/§2.4、SRS §19.3“验收：客户授权确认”、TECH §16.5“冻结授权验收人…其次项目客户成员（**授予验收范围者**）”“未披露的门户内容分别返回 409/422”“先按披露 scope 裁剪”；仅具 `progress` 的成员不得被冻结为验收人，也不得查看/确认/退回验收。
- **实测（真实 `hope-api` + 独立隔离库，`s2-reverify/probes/b3s2-probe.log`）**：探针项目 `PM-PROBE-SCOPE-*` 仅将 `buyerLimited` 加入 `pm_member`，`rights={"scopes":["progress"]}`；`pm` 调用 `POST /api/v1/staff/projects/{p}/acceptances` → `200`，DB `pm_acceptance.reviewer_id = buyerLimited.member_id`（`reviewer_is_buyerLimited=True`）；`buyerLimited` 调 `GET /api/v1/portal/acceptances/{id}` → **`200`**；调 `POST /portal/acceptances/{id}/decide`（`items[passed=true]`）→ **`200 {"conclusion":"passed"}`**，DB `passed|buyerLimited`，同时写入节点事实与分期触发（证明在线通过通道本身工作）。预期：`reviewer_id` 不应冻结未披露 acceptance 的成员，查看/确认均应 `422 04_017_ROUND/04_014_ROUND`。
- **影响**：披露 scope 失效/撤权不即时的验收越权；仅被开放“进度”的客户联系人可替客户确认或退回验收，进而触发验收节点/收款事实并推动项目通过；与 E2E S03/S07（buyerLimited 无验收条目）仅覆盖“未成为 reviewer”场景不同。
- **复现**：见上（`/home/trae/b3-qa-evidence/s2-reverify/probes/b3s2_probe.py` 第 1 段）。
- **修复与复验**：`create_acceptance` 的 reviewer 候选 SQL 追加 `rights` 解析/过滤（至少 `acceptance` scope，兼容数组、`{"scopes":[]}`、布尔键与 `*`/`all`；无合格成员时 `reviewer_id=NULL` 或按契约处理）；`portal_acceptance_view/decide` 无论 `reviewer_id` 是否有值都必须 `scope_permits(rights,"acceptance")`（`reviewer_id` 仅追加“指定验收人”限制）；补负向（仅 progress 成员不可成为 reviewer、不可 view/decide，含冻结后撤销 scope）与正向（联系人匹配的 acceptance-scoped 成员）；前端按真实错误码禁用；E2E S07 增断言。

#### B3-S2-QA-02（高，阻断）`API-04-025` 线下补签通过未写验收节点事实、未触发 CT-06 验收分期

- **位置**：`crates/delivery/src/service.rs:2443-2484`（`sm0401-1-a05` 的 `conclusion_state=="pending"` 线下补签分支：校验双人复核后 UPDATE `pm_acceptance.conclusion='passed'` 并写 `pm_event`，但未调用 `on_acceptance_passed`）；对比 `crates/delivery/src/portal.rs:769-771` 在线通过会调用；`on_acceptance_passed` 定义于 `service.rs:3870-3907`，负责 `ct_event kind='delivery_node' pm_node:acceptance:{id}:passed` 与 `evaluate_contract_triggers(TriggerMatcher::Acceptance)`。
- **预期**：02 §2.4 线下签署由独立复核人复核通过、SRS §19.3 验收规则、TECH §16.4/§16.5（“线下补签通过由 025 同事务落 passed 并写双人复核事件”；CT-06 验收节点达成写触发事实/幂等通知/待办）；线下与在线通过应产生同一验收节点与验收款触发事实（幂等、不建应收）。
- **实测（真实 `hope-api` + 独立隔离库）**：合同 `HT-PROBE-OFFLINE-001` 已生效，生效版本 `payment_terms=[{installment:1,amount:"10000.00",trigger:"验收"}]`；项目 `PM-PROBE-OFF-*` 置 `review`，验收轮次 `pending` 且 `signed_file_id`（ready 文件）+ `verified_by=admin`（非项目经理）为夹具；`pm` 携审批单调 `POST /api/v1/staff/actions/pm-project/{p}/sm0401-1-a05` → **`200 {"status":"accepted"}`**；DB `pm_acceptance.conclusion=passed`、`verified_by` 非空、`pm_project.status=accepted/completed_at`，`pm_event acceptance_passed=1`，但：`ct_event event_key=pm_node:acceptance:{acc}:passed` **=0**、`ct_event version_id=生效版本 AND kind='installment_trigger'` **=0**、`kind='notify'` **=0**。预期：节点事实 1、验收期次 trigger 1 + 财务通知 1 + 负责人待办 1；撤销时才能相应写调整事实。
- **影响**：按正式需求走“项目经理上传线下凭据 + 独立复核 → 025 整体通过”的合同永远不会生成验收节点事实和验收款触发，财务无法据事实生成应收；与在线通过路径不一致；后续验收撤销也无法产生调整事实。
- **复现**：见上（探针脚本第 2 段；先置项目 `review` 再 025）。
- **修复与复验**：在 025 线下补签分支 UPDATE `passed` 后同事务调用 `on_acceptance_passed(tx, ctx, &project, acc_id, milestone_id)`（内部事件键幂等；在线已通过分支已有 portal 写入，可再调用以确保幂等一致）；补 Rust 集成：线下补签通过断言 `pm_node:acceptance:*:passed=1`、`installment_trigger=1`、`notify=1`、`desk_todo=1`、无 `fin_*`，重复确认不增；撤销验收后 `installment_adjust=1` 且原事实保留；E2E S07 覆盖 025 补签正向。

#### B3-S2-QA-03（中高，阻断）主管级动作 `A05/A07/A08/A09` 对全部 `project_service` 放开，跨项目越权

- **位置**：`migrations/20261224001200_b3_project.sql:465-469`（`project_service` 的 `pm_project sm0401-1-a05/a07/a08/a09` 均 `all_authorized`）；`crates/delivery/src/service.rs:2213-2628`（`transition_project` 只做 `authorize_existing` 与状态/审批/业务校验，无“仅项目经理/交付主管”对象校验）；正式矩阵 `数据库详细设计-V1.0.md` SM0401-1：A05 验收人、A07/A08/A09 交付主管；02 §2.5“项目经理管理本项目…交付主管审批异常”。
- **实测（真实 `hope-api` + 隔离库）**：探针项目 `PM-PROBE-SCOPE-*` 项目经理为 `pm`，`pm_member` 无 `pm2`；`pm2`（`project_service`，非本项目成员，仅同主体）调用 `POST /api/v1/staff/actions/pm-project/{p}/sm0401-1-a09` `{reason:"非本项目成员的服务人员终止"}` + `If-Match` 当前版本 → **`200 {"status":"ended","action_code":"sm0401-1-a09"}`**，DB 项目变 `ended`。预期非本项目成员且非交付主管应 `403/404`（`all_authorized` 仅应授予真正交付主管或其范围）。
- **影响**：项目隔离与最小权限破口——任意 `project_service` 员工可对同主体内任意项目执行终止（无需审批）、复工、暂停（持审批）、通过（持审批）；`p2` 不能读/写项目业务动作但可终止项目，违反“逐对象与项目隔离”“交付主管”角色边界；TECH §16.6 将此记为 all_authorized 是 A 口径实现限制而非正式契约。
- **复现**：以另一 `project_service` 账号（非项目成员）对目标项目调用 `POST /staff/actions/pm-project/{id}/sm0401-1-a09` 并带当前 `If-Match`。
- **修复与复验**：为交付主管动作增加服务端对象校验（如操作人须为项目经理的上级/部门负责人或显式“交付主管”授权；或新增独立主管权限点/角色绑定，`all_authorized` 不得直接授予全部 `project_service`）；至少保证非项目成员且非主管的 `project_service` 对 A05/A07/A08/A09 返回 403/404；补负向（其他 `project_service` 终止/复工/暂停/通过均拒）与正向（主管/项目经理按矩阵允许）；同步更新 TECH §16.6 与权限规则说明；E2E S01/S08/S09 适配。

#### B3-S2-QA-04（中，阻断）合同变更后新版本标的 UUID 与项目 `pm_scope` 脱节，CT-06 与履约待办收口失效

- **位置**：S1 `crates/contract/src/service.rs:3904-3927`（`transition_change` 新版本重新 `INSERT INTO ct_line`，全部生成新 UUID，仅 `stable_key` 语义沿用）；S2 `crates/delivery/src/service.rs:318-333`（`scoped_projects`：`s.line_id IN (SELECT id FROM ct_line WHERE version_id=$2)`，`$2` 为当前 active 版本）；`crates/contract/src/pm_link.rs:207-258`（`complete_project_job_if_done` 按旧 `line_id` + `version_id` 查 `ct_line.qty`，新版本查不到返回 false）；`crates/delivery/src/**` 与 `crates/iam` 均未使用 `stable_key` 映射（检索 0 处）。
- **预期**：02 §2.3“需要补充协议的，待协议生效后更新基准”与 §2.5“多个项目共用同一节点…全部指定条件满足才通知财务”；合同变更生效后生效版本仍承载同一标的，既有项目应继续参与 CT-06 节点判定与履约待办收口（按 `stable_key` 对齐或更新映射）。
- **实测（静态复现）**：合同 K 有 active v1、项目 P1/P2 的 `pm_scope` 指向 v1 的 `ct_line` L1（E2E 库实测 `pm_scope.line_id` 为 v1 标的 UUID）；执行 S1 变更 `API-03-006→029→030` 后 active 变为 v2，v2 的 `ct_line` 为全新 UUID（L1'），`pm_scope.line_id` 仍为 L1 → `scoped_projects(K, v2)` 返回空数组（`all_projects_ready` 直接 false，永不评估/触发 v2 上线/验收/里程碑期次）；`complete_project_job_if_done(K, v2, L1)` 查 `ct_line WHERE id=L1 AND version_id=v2` 返回 None → 项目验收通过也不置 `ct_delivery_job done`。未做端到端黑盒（需走合同变更审批+财务生效夹具），代码路径确定且 S2 现有 6 项集成/9 场景均未覆盖合同变更后项目联动。
- **影响**：合同补充协议（减价/增补/延期）一经生效，既有项目的后续收款节点触发与履约待办收口全部静默失效；与“变更后按最新有效版本重新核对”“多项目共用节点”要求冲突。
- **复验/修复**：S2 侧按 `ct_line.stable_key` 解析当前版本对应 `line_id`（`pm_scope`/`ct_delivery_job`/`scoped_projects`/`complete_project_job_if_done` 统一解析），或在 S1 变更生效事务同步迁移 `pm_scope.line_id`/`ct_delivery_job.line_id` 到新版本同 `stable_key` 标的并新增唯一映射；补 S1→S2 集成测试（项目立项后合同变更生效，再达成上线/验收节点：assert trigger 一次、通知/待办、项目通过后 job done），并纳入 E2E S06/S09。

### 17.4 §19 中 S2 可测项与顺延项判定（不得把顺延写成通过）

| 范围 | S2 已实现并可证 | 缺口/顺延（不判通过） |
|---|---|---|
| §19.1 事件 3 上线确认 | 上线验证成功写 `delivery_node` 上线事实；按生效版本 `上线` 条款、全部未终止相关项目均有成功上线批次后仅写一次 `ct_installment_trigger`+`ct_notify`+负责人待办；回退写 `installment_adjust`/`ct_na` 不删原事实；不建 `fin_*`（E2E S06/S09、库触发计数、Rust it_04_01） | 应收生成、预收抵扣、核销、到账属 B4；`fin_*` 0 表，**§19.1 财务列不判通过** |
| §19.1 事件 5 提交验收/整改 | 客户退回必填原因→生成整改任务、项目 `review→running`、保留原轮次；不触发验收节点款（E2E S07、Rust it_04_01/04） | 整改任务后续 S3 工单/重新提验由 S2 新建轮次；财务无变化属 B4 |
| §19.1 事件 6 验收通过 | 在线客户逐项全部通过（`passed`）：写 `pm_node:acceptance:*:passed`、验收条款全部相关项目通过后触发一次 `ct_installment_trigger`/通知/待办、不自动置项目 `accepted`（E2E S07、独立探针 P1 实测 node=1/trigger=1）；多项目共用节点仅一次 | **线下 025 补签通过路径未写节点/未触发验收款（B3-S2-QA-02 阻断）→ 本节点规则不通过**；B4 应收 15,000 不判通过 |
| §19.1 事件 1/2/4/7/8（生效/到账/质保） | 生效触发 S1 已验收；质保结束仅保留待触发事实，S2 不自动触发；到账/核销 B4 | 事件 2/4/7 到账/核销/预收属 B4；事件 8 质保结束触发与尾款应收属 B4/B6；**均不判 S2 通过** |
| §19.2 例外 1 减价/退款；2 跨合同到账；5 账单异议 | 例外 1 合同侧差额与 `contract_change_pending` 事实仅登记不改财务；例外 3 新报表走项目变更草稿/客户确认（E2E S08） | 1 调减应收/反核销/退款/发票调整 B4；2 跨合同分配 B4；5 账单异议 B4；**不判通过** |
| §19.2 例外 3 新需求新增报表 | 项目变更草稿→客户退回/确认→更新排期；金额仅事实（B3-D-28） | 工单区分缺陷/新需求 S3；客户确认前不产生额外应收由 B4 验证 |
| §19.2 例外 4 上线凭据重复提交 | 触发事件键/通知/待办唯一，重复上线成功不新增触发；回退调整事实保留原记录（Rust/E2E、库 1 次 trigger） | 重复提交新上线批次本身不重复触发已证；B4 应收去重/调整续验 |
| §19.3 合同与项目/一项目一主合同 | 按合同生效版本立项、一个项目一主合同、标的分阶段累计分配不超量、多项目独立（E2E S02/S07） | **合同变更（补充协议）后标的映射断链（B3-S2-QA-04 阻断）→ 合同与项目规则不通过**；资产/权益与工单 S3/B4 |
| §19.3 验收 | 客户授权确认（reviewer/acceptance scope）、逐项意见、逾期不自动通过、线下凭据双人复核非项目经理；在线通过不自动 accepted（Rust/E2E） | **披露 scope 被 reviewer_id 绕过（B3-S2-QA-01 阻断）；线下 025 补签缺触发（QA-02）→ 验收规则不通过**；线下凭据上传/复核端点与交付签收属 B3-D-19/22 后续禁用 |
| §19.3 签署方式/合同生效 | S1 已验收（线下双人复核、首款门槛等）；S2 提前开工仅写首款事实不校验财务 | 第三方电签禁启用；电子签约/首款 B4 认领跨批不判通过 |
| §19.3 维护权益/工单时限/工单关闭 | 无 S2 实现（按 B3-D-30 明确归属） | 维护/资产/租户/服务工单分别 B4/S3 → 未实现，不判通过 |
| §19.3 应收与开票/对账/退款与调整 | S2 仅写节点/调整事实，不建 `fin_*`、页面禁财务结论词（E2E S09 0 词） | 应收/开票/逾期/对账/退款/反核销/业绩全部 B4 → 未验证，不判通过 |

### 17.5 非阻断观察、残余与未测项

- **B3-S2-OBS-01（中低，非阻断，文档）`PRODUCT.md` 缺模块 04 S2 补充**：`b3/product de94e10` 与基线中仅有 S1 3.4/5.5/6.8，无 3.5/5.x/6.x 的 UI-04 页面清单、SM04 全部动作码、§19 S2 验收场景；本轮交互/验收依据实际落到 UI-04 正式页、API-04 与 TECH §16 + E2E。建议 02/04 补 PRODUCT S2 章节，避免后续 S3/前端口径缺口。
- **B3-S2-OBS-02（低，非阻断）权限目录编号格式**：`crates/core/src/permissions.rs` 94 条 API-04 中，`077–094` 写成 `API-04-77`…`API-04-94`（两位），其余为三位 `API-04-001`…；权限码 `api.04.77` 等与文档 `API-04-077` 不一致。运行时未用该字段鉴权，但影响追踪/报表一致性，建议统一。
- **B3-S2-OBS-03（低，非阻断，口径）线下复核人“有权限”未校验**：`portal_decide`/`025` 仅校验 `verified_by` 非空且非项目经理、证据 `ready`；不校验复核人在职/有项目验收权限（E2E 用 `org_admin` 的 admin 员工作为独立复核人通过）。与 02 §2.4“另一名有权限的人员复核”有口径差异（TECH B3-D-19 已登记为 A 口径非项目经理），建议产品确认并在 B4/后续补权限校验。
- **B3-S2-OBS-04（低，非阻断）门户列表分页可能提前截断**：`portal_list` 先取 `limit+1` 再按 `scope_permits(progress)` 过滤，若前 `limit+1` 条均为无 progress 的项目，返回空列表且 `has_more=false/next_cursor=null`，后面可见项目不会被翻到（不泄露数据）。建议与 B3-QA-07 同类处理（SQL 过滤或循环补齐）。
- **B3-S2-OBS-05（低，非阻断）CT-06 验收类条款未区分阶段/初验/终验**：`classify_trigger` 将 `验收/初验/终验/阶段/accept` 统一归 Acceptance，任一项目存在任一 `passed` 验收轮次即满足；TECH B3-D-25 已登记为 A 口径。若合同同时约定阶段验收与终验两期，需产品确认是否允许合并触发。
- **B3-S2-OBS-06（低，非阻断）证据与复跑说明**：04 共享 S2 证据 `gitCommit=3b0dd80`，最终基线 `10dfb6c` 仅 `PROGRESS.md` 10 行差异；独立复跑在本轮 `10dfb6c` 干净树同得 9/9、175 断言、25 截图（S2 报告未含 `gitDirty` 字段，S1 报告为 `false`）。建议 S2 脚本补齐 `gitDirty`/环境说明；`b3/project-frontend` 合并后未见脚本/实现差异。
- **已登记跨批/禁用边界（不判通过）**：`pm_member` 写接口缺失（B3-D-18，自动建经理成员、客户披露用夹具）；线下凭据上传/独立复核端点缺失（B3-D-19）；售后接收独立接口缺失（B3-D-20，015 即记接收）；工时确认/计费与风险解除/巡检无 API（B3-D-21，派生视图）；交付签收无接口（B3-D-22）；项目动态发布/成员维护禁用（B3-D-30）；B5 审批中心无创建/决定接口（以已通过 `wf_instance` 夹具验证消费侧）；客户门户无变更列表接口（按通知 UUID 打开 UI-04-11）；这些在前端均禁用/注明归属，不写入通过结论。
- **未测/限制**：压测未做；未做动态渗透/备份恢复/离线安装/部署；Node 本地 v22 与 CI Node 24 版本差异以本地门禁+CI success 交叉；S2 E2E 独立复跑使用 localhost 三基址（Secured Cookie 约束同 S1 说明）；`B3-S2-QA-04` 为代码路径确认未做全链黑盒。

### 17.6 最小修复集、复验条件与状态建议

**最小修复集（4 项阻断关闭前不可复验）**：
1. `B3-S2-QA-01`：冻结验收人过滤 `acceptance` scope；门户 view/decide 始终校验 `scope_permits(acceptance)`（`reviewer_id` 只作附加限制）；补负向（仅 progress/撤权成员不可选不可确认）与正向；前端按真实错误码；E2E S07。
2. `B3-S2-QA-02`：025 线下补签 `passed` 同事务调用验收节点评估（节点事实+CT-06 trigger+notify+待办，幂等、无 `fin_*`）；补线下补签正向/重复/撤销调整测试与 E2E。
3. `B3-S2-QA-03`：主管动作 A05/A07/A08/A09 增加服务端对象/角色校验（交付主管范围，不得全部 `project_service` 跨项目放开）；补其他 `project_service` 负向与主管正向；同步 TECH §16.6。
4. `B3-S2-QA-04`：合同变更生效后 S2 标的按 `stable_key` 映射到 active 版本 `ct_line`（或变更事务同步更新 `pm_scope`/`ct_delivery_job.line_id`），保证 `scoped_projects`、CT-06 与 `complete_project_job_if_done` 继续生效；补合同变更后节点触发/待办收口集成测试。
5. 非阻断项随修：PRODUCT S2 补充（02/04）、权限编号统一、线下复核权限口径确认、门户分页、CT-06 阶段/终验归类确认、S2 E2E `gitDirty` 证据；更新 `docs/PROGRESS.md`/`TECH.md`（状态仍保持「待验收」直到复验）。

**复验条件**：
1. 三分支（`b3/project`、`b3/project-frontend`、`b3/product`）提交修复并回填本节复验结论；CI 四任务 success；未合并 main、未打 tag、未部署。
2. 本地独立重跑：`cargo fmt/clippy/build/test` 全绿（75+新增，含 it_04_06 回退保留 B1/B2/B3 规则）；迁移两次幂等+回退演练保持 `pm_tables_after=0` 且 `ct=176/cms_site=13/B2=169` 不变；前端 typecheck/test/build 通过（210/173+新增）；真实浏览器 S2 E2E 9/9+新断言、S1 回归 13/13；重跑 17.3 四个阻断探针全部符合预期（QA-01 仅 progress 成员 view/decide 均 422、不再冻结；QA-02 线下 025 后 node/trigger/notify/待办各 1、无 fin；QA-03 非成员 `project_service` 终止等 403/404、主管可用；QA-04 变更生效后 CT-06 仍触发一次且项目通过后 job done）。
3. 通过前 `docs/PROGRESS.md` S2 保持「待验收」，不得转「已验收」；§19 顺延项继续不得写成通过。

---

## 18 B3 S2 模块 04 项目交付第二轮独立复验（4 项阻断全部关闭；目标分支可转「已验收」）

> 复验日期：2026-12-25（北京时间）
> 验收人：05 独立质量与安全（只读审查，未修改被测实现；仅追加本节 `docs/QUALITY.md`，按指令未改 `docs/PROGRESS.md` 状态）
> 复验对象：`origin/b3/project-frontend` HEAD `c9a5c65`（含后端修复 `2a3525c`/`03435fb`、迁移 `0013`、前端 `1467c65`；合并 `project-fix` 提交 `4562798`；`c9a5c65` 仅更新 `PROGRESS.md` 6 行）
> 对照基线：`origin/b3/project-fix`=`03435fb`（修复本体）；`origin/b3/project`=`1d578e9`、`origin/b3/product`=`767cc37` 仍停留 §17 文档提交（见 18.5 分支同步说明）
> CI：`51751029496`（head `1467c65`）与 `51752579861`（head `c9a5c65`）均 `completed/success`，四任务（文档与基线检查 / 探测业务目录 / Rust / Node）全绿
> 验收依据：同 §17（02 正式需求 §2/§5、SRS §19、数据库设计 04.01–04.18 与 SM0401-1、API-04-001..094、UI-04、TECH §16.10/16.11、PROJECT D-011）
> 独立证据归档：`/home/trae/b3-qa-evidence/s2-reverify2/`（`probes/probe.py`、`probes/probe.log`、`probes/probe-results.json`、`probes/rust-gates.log`、`probes/node-gates.log`、`probes/migration-drill.log`、`s2-e2e/`、`s1-regression/`、`ci/`）

### 18.1 结论

**通过。目标版本 `c9a5c65` 的 4 项阻断 `B3-S2-QA-01`～`04` 全部关闭，无残余阻断，可转「已验收」。** 逐项以隔离 PG18 + 真实 `hope-api` 黑盒探针复验，82/82 断言通过（非仅读测试代码）；Rust 77 项、前端 212/175、S2 真实浏览器 E2E 9/9 场景 226 断言、S1 回归 13/13 场景 223 断言、CI 两轮四任务、迁移 0013 两次幂等/回退/重迁移与 B1/B2/B3 规则保留均独立实测通过。压测未做。

| 阻断编号 | 等级 | 本轮结论 | 独立探针实测摘要 |
|---|---|---|---|
| `B3-S2-QA-01` | 高 | **关闭** | 仅 `progress` 客户成员创建验收时 `reviewer_id=NULL`（不再被冻结）；历史脏数据置 `reviewer_id` 后查看 422 `04_017_ROUND`、确认 422 `04_014_ROUND`，验收仍 `pending`、项目状态不变、node/trigger/notify/待办均 0、无 `fin_*`；仅 `acceptance` 成员可正常查看/确认 |
| `B3-S2-QA-02` | 高 | **关闭** | 025 线下补签通过后 `pm_node`、`ct_installment_trigger`、通知、待办各 1 且无 `fin_*`；重复调用 422 `04_025_STATE` 不新增；撤销写 `installment_adjust` 且保留原 trigger；不合格复核人（无权限/离职/项目经理/操作人自复核）均 422 `04_025_EVIDENCE` 且零副作用、审批未消费 |
| `B3-S2-QA-03` | 高 | **关闭** | 非项目成员同角色 `project_service` 对 A05/A07/A08/A09 全部 403 `FORBIDDEN`，项目状态/版本/事件/待办/审批消费/验收快照前后完全一致；交付主管（经理链上级）与项目经理正向 A07/A08/A09 均 200，A05 正向由项目经理在 QA-02 验证 |
| `B3-S2-QA-04` | 高 | **关闭** | 真实 API 立项→里程碑→A01/A02→交付→A03→合同变更（减价 1000）生成 v2 新标的 UUID（同 `stable_key`）；`pm_scope`/`ct_delivery_job` 仍指向旧 v1 UUID 时 0013 回填与代码 `stable_key` 解析均生效；025 通过后 CT-06 在 v2 触发 1 次（14000.00/期次 1）、通知/待办各 1、job `done`、无 `fin_*` |

### 18.2 独立环境与门禁实测

- **环境**：隔离 PG18 集群 `/tmp/qa-s2r2-pgdata`（`127.0.0.1:55439`，`hope_migrator`/`hope_runtime` 分离，`check-separation` 通过）；Rust `1.100.1`（`RUSTUP_TOOLCHAIN=stable`，`CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/home/trae/cc`）；Node `v22.23.4` / pnpm `10.12.4`（CI 为 Node 24，以本地门禁 + CI success 交叉）；Chrome `/opt/google/chrome/chrome` + `/home/trae/preview-pw` `playwright-core`。被测树 `c9a5c65` 干净，S2/S1 报告 `gitDirty=false`。
- **Rust 门禁**（`probes/rust-gates.log`）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets` 全 `rc=0`；`cargo test --workspace --all-features -- --test-threads=4` **77 passed / 0 failed**（单元 36：core 15、contract 10、crm 5、iam 2、settings 1、delivery 3；集成 41：b1 8、b2 19、b3 6、b3_project 8，含新增 `it_04_07`/`it_04_08`；无 `#[ignore]`、无弱断言 `assert!(..||..)`）。
- **前端门禁**（`probes/node-gates.log`）：`pnpm install --frozen-lockfile`、`pnpm -r typecheck`、`pnpm -r test`、`pnpm -r build` 全 `rc=0`；`admin-web` 25 文件 **212 passed**（行 99.49% / 分支 93.59%），`web` 18 文件 **175 passed**（行 87.67% / 分支 80.48%）。
- **真实浏览器 E2E**：
  - S2（`s2-e2e/e2e-results.json`，独立库 `hope_b3_project_ui` + 独立 API/预览/Nuxt）：**9/9 场景、226/226 断言**，`gitCommit=c9a5c65`、`gitDirty=false`，86 夹具、36 截图；含 S01 披露、S03 并发幂等/重复提交、S07 验收阻断回归、S09 合同变更联动。
  - S1 回归（`s1-regression/e2e-results.json`，独立库 `hope_b3_ui`）：**13/13 场景、223/223 断言**，`gitCommit=c9a5c65`、`gitDirty=false`，39 夹具、30 截图。首跑以 `127.0.0.1` 三基址时因 `Secure` Cookie 未被 `APIRequestContext` 回传致 API 401（非实现缺陷）；按 §17 说明改用 `localhost` 三基址后全绿，归档为通过轮。
- **CI 独立核对**（`ci/run-*.json`）：`51751029496` head `1467c65`、`51752579861` head `c9a5c65`，均 `success`；四任务 `文档与基线检查`、`探测业务目录`、`Rust（格式、静态检查、构建、迁移校验、测试）`、`Node（类型检查、测试、构建）` 均 `success`。
- **迁移 0013 与回退演练**（`probes/migration-drill.log`，独立库 `hope_qa_drill`）：`migrate` 两次幂等（14 个迁移，0013 仅一次生效）；迁移后 `tables_total=124`、`pm=18`、`ct=12`、`rules_total=566`、`rules_pm=170`、`rules_ct=176`、`cms_site=13`、`cms_%/crm_%=127`，`project_service` A05/A07/A08/A09 四条规则均 `self_and_collab`；执行 `b3_s2_fix_rollback.sql` 后四条恢复 `all_authorized`、`_sqlx_migrations` 0013 记录移除、`rules_total` 仍 566；再 `migrate` 恢复 `self_and_collab`；执行 `b3_project_rollback.sql` 后 `pm_tables=0`、`rules_pm=0`，而 `ct=176`、`cms_site=13`、`cms_%/crm_%=127`、非 B3 规则总数 220 均不变（`rules_total=396`）；再次 `migrate` 全部恢复（`tables_total=124`、`rules_total=566`、`rules_pm=170`、四条 `self_and_collab`），`check-separation` 通过。**B1/B2/B3 规则保留，未误删。**

### 18.3 四项阻断逐项复验（真实 API 探针）

探针脚本 `probes/probe.py` 以独立 PG18 库 `hope_qa_probe`（真实 `hope-migrate` 迁移+bootstrap、运行账号 `hope_runtime`）+ 真实 `hope-api`（`127.0.0.1:18091`）执行；全部业务写操作走真实 HTTP（`/auth/sessions`、`If-Match`、`Idempotency-Key`），仅合同/项目/审批前置状态与 B3-D-18/19 缺失接口所需夹具用 SQL 构造。

1. **`B3-S2-QA-01` 验收披露 scope 绕过 → 关闭**
   - 修复位置：`crates/delivery/src/service.rs:1953-1978`（仅从 `pm_member.rights` 含 `acceptance` 的客户成员冻结 `reviewer_id`）；`crates/delivery/src/portal.rs:395`（查看）与 `:568`（确认）始终校验 `scope_permits(rights, "acceptance")`。
   - 实测：p1 仅挂 `progress` 成员，`POST /staff/projects/{p1}/acceptances` 200 且 `reviewer_id=NULL`；SQL 模拟历史脏数据置 `reviewer_id=buyerLimited` 后，客户查看 `GET /portal/acceptances/{acc}` → **422 `04_017_ROUND`**，确认 `POST .../decide` → **422 `04_014_ROUND`**；验收仍 `pending`、`reviewer_id` 未被改写、项目仍 `running`，`pm_node`/`installment_trigger`/`notify`/`desk_todo` 均 0、`fin_*` 表 0。正向 p1b 仅 `acceptance` 成员：冻结 `reviewer_id=buyerAccept`，查看 200；线下复核人为无验收权限 `site_operator` / 离职员工时确认均 422 `04_014_ROUND` 且零副作用；换在职且有 `pm_acceptance` 权限的复核人后确认 200 `passed`，node/trigger/notify/待办各 1、无 `fin_*`。

2. **`B3-S2-QA-02` 025 线下补签不写节点/不触发 CT-06 → 关闭**
   - 修复位置：`crates/delivery/src/service.rs:2643`、`:2687`（025 `passed` 同事务调用 `on_acceptance_passed` 与项目状态收口）；`:4076` `on_acceptance_passed`；`crates/delivery/src/portal.rs:807`（门户通过同路径）；`:272` `verifier_eligible`（在职员工+启用后台账号+有效绑定/规则具备验收权限）；`crates/contract/src/pm_link.rs` 分期事实/通知/待办幂等键与调整写入。
   - 实测：p2 线下凭据 `ready`、复核人为 `site_operator`/离职员工/项目经理本人/操作人自复核（普通项目成员 `pm3`）时，025 均 **422 `04_025_EVIDENCE`**，项目仍 `review`、验收 `pending`、node/trigger/notify/待办 0、对应 `wf_instance.consumed_at=NULL`（事务回滚）；换合格复核人后 025 200 `accepted`，`pm_node:acceptance:{acc}:passed=1`、`installment_trigger=1`（facts：期次 1、金额 `10000.00`、`trigger=验收`、`trigger_source=pm_acceptance`）、`notify=1`、`desk_todo=1`、`fin_*` 表 0，项目 `completed_at` 非空且 `pm_event acceptance_passed=1`；换新幂等键重复调用 → **422 `04_025_STATE`**，四类计数不增；撤销验收（`sm0415-1-a03`）→ 验收 `revoked`，`installment_adjust=1`、原 `installment_trigger` 仍为 1、调整通知 1、调整待办 1。

3. **`B3-S2-QA-03` A05/A07/A08/A09 跨项目越权 → 关闭**
   - 修复位置：`migrations/20261225001300_b3_s2_fix.sql:16-22`（`project_service` 四条规则由 `all_authorized` 收敛 `self_and_collab`）；`crates/iam/src/service.rs:314` `fill_pm_project_target`（合同/项目成员+项目经理+交付主管经理链/部门负责人为协作范围）；`crates/delivery/src/service.rs:198` `is_project_supervisor` 与 `:317` `authorize_project_transition`（A05 限项目经理/项目成员；A07–A13 限项目经理/交付主管）。
   - 实测：同角色非成员 `project_service` `pm2` 对 4 个合法状态项目（A05 `review`、A07 `running`、A08 `paused`、A09 `running`）且带合法已批审批单调用，全部 **403 `FORBIDDEN`**；调用前后业务快照完全一致（`pm_event=8`、`ct_event=8`、`desk_todo=3`、已消费审批=2、5 个项目 `status|row_version`、验收 `pending|row_version`），`wf_instance.consumed_at` 均未写。正向：交付主管 `lead`（项目经理 `pm` 的经理链上级）在 p_lead 上 A07/A08/A09 均 200（`paused→running→ended`）；项目经理 `pm` 在 p_neg_a07 上 A07/A08/A09 均 200；A05 正向见 QA-02。

4. **`B3-S2-QA-04` 合同变更后标的断链 → 关闭**
   - 修复位置：`migrations/20261225001300_b3_s2_fix.sql:25-80`（按 `stable_key` 将既有 `pm_scope`/`ct_delivery_job` 回填至 active 版本标的，含唯一键冲突保护与幂等）；`crates/delivery/src/service.rs:469` `scoped_projects`（按合同+`stable_key` 解析 active 标的）；`crates/contract/src/pm_link.rs:137/164/218`（`project_job_for_line`/`line_has_any_job`/`complete_project_job_if_done` 按 `stable_key` 解析）。
   - 实测：真实 API 立项 200 并领取 job `pending→running`；里程碑→A01→A02→交付→A03 至 `review`；sales 创建变更（`reduce -1000.00`）→ 审批夹具 → 送审核准 → finance 生效 200 生成 v2，`ct_line` 新 UUID 且 `stable_key` 不变，金额 `14000.00`；此时 `pm_scope`/`ct_delivery_job` 仍指向旧 v1 标的 UUID（与 04 集成测试一致）；执行 0013 回填后两者均指向 v2 同 `stable_key` 标的且二次执行幂等；再将两者重置回旧 v1 UUID 以验证代码层解析；发起验收并 025 通过 200 `accepted` 后，`pm_node` 记在 v2（1 次）、`installment_trigger` 在 v2 1 次（金额 `14000.00`/期次 1）、`notify=1`、`desk_todo(installment:1)=1`、`ct_delivery_job state=done`、`fin_*` 表 0；重复 025 → 422 `04_025_STATE`，trigger/待办不新增。

### 18.4 顺带项核验

- **权限编号 `API-04-077..094` 与两位别名并存**：`GET /auth/me`（`project_service`）返回 194 项，其中 API-04 三位主编码 85 项、两位别名 85 项（另 24 项为 API-03 等其他资源，无 API-04 别名）；`API-04-077..094` 与 `API-04-77..94` 全部成对存在，主/别名 `resource`、`action` 一致，无孤立别名、无孤立主编码、无重复 `(api_id, code)`；主码 `api.04.NNN`、别名 `api.04.NN` 与编号一一对应。静态核对后端 `crates/core/src/permissions.rs` 与前端 `apps/admin-web/src/lib/permissions.ts` 目录均 94 条三位编号 `001..094`、无缺号/重号；`hasPermission` 两位→三位归一由前端单测与 S2 E2E 覆盖（后端目录测试仍断言两位 `API-04-77` 不在目录内，别名由 `/auth/me` 动态输出，与 TECH §16.10 一致）。
- **线下复核人在职与权限校验**：见 QA-01/QA-02——无验收权限 `site_operator`、离职员工、项目经理本人、操作人自复核均被拒（025 为 422 `04_025_EVIDENCE`；门户为 422 `04_014_ROUND`），且零副作用、审批不消费；在职且有验收权限的复核人通过。
- **受限门户分页不截断**：同一客户成员 4 个项目按 `updated_at` 倒序为 2 个无 `progress`（仅 `acceptance`，较新）与 2 个有 `progress`（较旧）；`GET /portal/projects?limit=1` 第 1 页返回 `visible1`、`has_more=true`、`next_cursor` 非空，携带游标第 2 页返回 `visible2`、`has_more=false`、`next_cursor=null`；`limit=2` 一页取全两个可见项目且 `has_more=false`；隐藏项目未泄露。

### 18.5 残余阻断与非阻断观察

- **残余阻断：0 项。** 未发现需按编号列出的残余阻断。
- **B3-S2-OBS-01（非阻断，文档，仍未关闭）**：`docs/PRODUCT.md` 仍缺模块 04 S2 的 3.5/5.x/6.x 补充（UI-04 页面清单、SM04 动作码、§19 S2 验收场景）；不影响本轮目标分支验收，建议 02/04 补档。
- **已关闭的非阻断项**：OBS-02 权限编号已统一为三位（两位仅作 `/auth/me` 兼容别名，无孤立）；OBS-03 线下复核人已校验在职+验收权限（注：仍按“具备验收权限规则”判定，未做对象级项目范围复核，属 A 口径，建议后续与产品确认）；OBS-04 门户分页改为循环补齐，已实测不截断；OBS-06 S2 E2E 已记录 `gitDirty=false`。
- **未变更口径**：OBS-05 CT-06 验收类条款阶段/初验/终验归类仍为 A 口径（本轮未要求改）；B4 `fin_*`、B5 审批中心、B3-D-18/19/20/21/22/30 等跨批/禁用边界同 §17.5，不判通过；压测未做。
- **分支/文档同步（非阻断，需助理/负责人处理）**：本次仅按指令在 `b3/project-frontend` 追加 §18 并单独提交推送；`origin/b3/project`（`1d578e9`）与 `origin/b3/product`（`767cc37`）仍为 §17 文档提交，且 `origin/b3/project` 未包含 `2a3525c`/`03435fb`（修复在 `origin/b3/project-fix` 并已并入目标分支）。目标分支 `c9a5c65` 自身完整可验收，但合并/发布前建议同步三分支文档与后端分支，避免后续基于旧 tip 合入回退修复。
- **低优先观察（非阻断，跨批口径）**：SM0401-1 中 A01/A02/A03/A06 矩阵角色为“经理”，现规则 `self_and_collab` 允许项目成员（协作范围内、不跨项目）；A05 已按“验收人”允许项目成员/项目经理。该口径与 §17 一致、未在本轮四项阻断范围内，建议下一批与产品确认是否进一步收敛到经理/指定验收人。
- **状态与交付**：`docs/PROGRESS.md` 未改，S2 仍为「待验收」；建议助理/负责人据此将 S2 转「已验收」并在 `PROGRESS.md` 引用本节与证据目录。本轮未改任何实现代码、未合并 main、未打 tag、未部署。

## 19 B3 S3 模块 05 工单管理独立质量验收（不通过：3 项阻断；不可转「已验收」）

> 验收日期：2026-12-25（北京时间）
> 验收人：05 独立质量与安全（只读审查，未修改被测实现；仅追加本节 `docs/QUALITY.md`，按指令未改 `docs/PROGRESS.md` 状态）
> 验收对象：`origin/b3/ticket-frontend` HEAD `df0a1c4`（含后端修复 `ae8784b`、`b20316f`，迁移 `0014`；`gitDirty=false`；后端 `crates/`、`apps/api`、`apps/worker`、`apps/migrate`、`migrations/`、`scripts/` 相对 `origin/b3/ticket-fix` 零差异，差异仅前端与文档）
> 范围：员工端 UI-05-04～12 九页 + 客户门户 UI-05-01～03 三页，79 个接口 API-05-001～079，19 张 `svc_*` 表，148 条 `svc_*` 最小权限规则
> 验收依据：02 正式需求 §3.3–3.7、SRS §19、专项操作权限与状态机矩阵 SM0505/SM0508、API 详细设计 API-05-001～079、页面交互 UI-05-01～12、数据库设计 04 工单 19 表、TECH §17（B3-D-31～40）、PROJECT D-013/D-017、PRODUCT §10.5
> 独立证据归档：`/home/trae/b3-qa-evidence/s3-ticket/`（`probes/probe.py`、`probe2.py`、`probe3.py`、`state-fixtures.json`、`part2-sla.json`、`part3.json`、`ssr-layer.json`、`migration-drill.log`、`probe-db-setup.log`；`gates/typecheck.log`、`test.log`、`build.log`、`rust-test.log`、`e2e.log`、`ci-*.log`、`ci-summary.jsonl`；`e2e/e2e-results.json` 与截图）

### 19.1 结论

**不通过。目标版本 `df0a1c4` 存在 3 项高等级阻断 `B3-S3-QA-01`～`03`，不可转「已验收」。** 独立复验以隔离 PostgreSQL 18 + 真实 `hope-api` + 独立 `hope-worker` + 真实 Chrome 执行黑盒探针与 E2E：状态机、扣次权益、门户披露/准入/内部备注三层、评价与回访幂等、自动关闭与重开零写入、越权隔离、迁移 0014 幂等/回退/重迁移、测试与 CI 真实性均通过；**SLA 解决钟的“暂停/等待客户时段不计时”语义整体失效**，暂停或等待客户期间仍被计入已耗时并触发超时升级，直接违背正式需求 §3.4.3“暂停解决计时”、§3.4.4“提交有效解决结果时暂止解决计时、等待客户确认的时段单列”和 §3.5“暂停中且未到期单独展示”。

| 阻断编号 | 等级 | 结论 | 独立探针实测摘要 |
|---|---|---|---|
| `B3-S3-QA-01` | 高 | **未关闭（阻断）** | A03 暂停后跨 2 个服务小时再恢复：`spent_seconds=7085`（应 0）、`due_at` 比应得提前 7085s；`svc_pause.excluded_seconds=7085` 已算出但未从 `spent` 扣除，暂停区段实际计入解决时限（`service.rs:1010-1011`、`defs.rs:740-775`） |
| `B3-S3-QA-02` | 高 | **未关闭（阻断）** | `input` 暂停状态把 `due_at` 置为 `now()-1s`（模拟暂停长时间到达原 projected 到期）后 Worker 2s tick：`breach_at` 写入、`desk_todo(svc_resolve_breach)` 生成 2 条（主办+主管），工单仍 `input`、解决钟仍 `paused`；暂停中误报超时升级（`worker.rs:246-247`、`defs.rs:772`） |
| `B3-S3-QA-03` | 高 | **未关闭（阻断）** | 提交方案进入 `verifying`（代码注释“暂止”）后：① `due_at` 过期即被 Worker 记 `breach_at` 并生成 2 条升级待办；② 等待客户约 2 服务小时后客户退回，`spent_seconds=6794`、`due_at` 缩短 6794s（应 0 且完整 P2 8 服务小时）；等待确认时段未单列而是继续计时/吞时限（`ops.rs:376-395`、`ops.rs:571-590`、`worker.rs:246-247`） |

### 19.2 独立环境与门禁实测

- **环境**：隔离 PG18 集群 `/tmp/qa-s3-pgdata`（`127.0.0.1:55457`，`initdb` 新建，`hope_migrator` 迁移/DDL、`hope_runtime` 运行账号，`check-separation` `violations=0`）；Rust `rustc 1.100.1`（`RUSTUP_TOOLCHAIN=stable`，`/home/trae/sysroot2/cc-wrapper.sh`）；Node `v24.x` / pnpm `10.12.4`；Chrome `/opt/google/chrome/chrome` + `/home/trae/preview-pw/node_modules/playwright-core`。被测树 `df0a1c4` 干净（`gitDirty=false`）。
- **Rust 本地门禁**（`gates/rust-test.log`）：`cargo fmt --all -- --check` 通过；`cargo test --offline --workspace --jobs 3` **92 passed / 0 failed / 0 ignored**（单元 42 = core 15、contract 10、crm 5、iam 2、settings 1、ticket 6、delivery 3；集成 50 = b1 8、b2 19、b3 6、b3_project 8、b3_ticket 9，含 `it_05_01`～`it_05_09`；无 `#[ignore]`、无 `todo!`/`unimplemented!` 占位）。
- **前端本地门禁**（`gates/typecheck.log`、`test.log`、`build.log`，全部 `RC=0`）：`pnpm -r typecheck`、`pnpm -r test`、`pnpm -r build` 全过；`admin-web` 30 文件 **242 passed**（行 99.55% / 分支 92.23%），`web` 20 文件 **188 passed**（行 88.73% / 分支 81.28%）。
- **真实浏览器 E2E**（独立库 `hope_b3_ticket_qa_e2e` + 真实 `hope-api:18458` + 独立 `hope-worker`(1s) + admin 生产构建 `:18461` + Nuxt 生产服务 `:18462`，`e2e/e2e-results.json`）：**21/21 场景、259/259 断言、12/12 页通过**，`gitCommit=df0a1c4a19460a513d6a6e8320a88c096db9d33e`、`gitDirty=false`。关键场景独立实测：`S-STF-403` 17/17（无权限直访 9 路由进 403 且零业务请求）、`S-STF-ACTION-ROUTES` 32/32（五码暴露、A04–A09 两层拒绝、A11 映射）、`S-STF-UI05-ELIG` 18/18、`S-STF-UI07-SOL-PAUSE` 9/9、`S-STF-UI08-SLA` 11/11、`S-STF-AUTO-CLOSE` 13/13、`S-STF-UI12-REVIEWS` 16/16、`S-STF-NO-EXPORT-CSRF` 4/4、`S-POR-UI01-SCOPE` 16/16、`S-POR-SITE-ADMISSION` 6/6、`S-POR-UI03-PROGRESS` 15/15（内部备注三层不泄露）、`S-POR-UI03-FEEDBACK-RATE-REOPEN` 15/15。注：E2E 的暂停/SLA 场景仅断言状态、暂停区段行与阶段标签，未校验暂停/等待客户后的已耗时与 `due_at` 数值，因此未拦住 19.1 三项阻断（见 19.5）。
- **CI 独立核对**（`gates/ci-summary.jsonl`、`ci-*.log`，`gh run view --log` 实取）：`51788892217` → `ebc0b3c40a9ce9f40b2c280a26ce8f840b5df316`（`success`，4 任务全过）；`51789575671` → `dbf1161bb1d74111c77aa043eea70b972cebeaf9`（`success`，4 任务全过）；`51790236953` → `df0a1c4a19460a513d6a6e8320a88c096db9d33e`（`success`，4 任务全过）。三个运行均为 `b3/ticket-frontend` 推送、结论 `success`；日志中 Rust 各目标 `0 failed / 0 ignored`、Node 测试文件与用例全过，无被忽略失败。
- **迁移 0014 与回退演练**（独立库 `hope_qa_s3_drill`，`probes/migration-drill.log`）：`migrate` 两次幂等（15 个迁移，0014 仅一次生效）；迁移后 `tables_total=143`（既有 124 + `svc_*` 19）、`rules_total=714`（既有 566 + `svc_*` 148；`ct=176`、`pm=170` 不变；`svc_*` 中 `resource='*'` 或 `action='*'` 通配规则 **0**）、`sys_calendar(svc-standard,rev1)=1`、`svc_sla_rule(standard,rev1)=4`、`cms_site=1`、`check-separation violations=0`。执行 `scripts/db/b3_ticket_rollback.sql`：`tables_total=124`、`svc_tables=0`、`rules_total=566`、`rules_svc=0`、`rules_ct=176`、`rules_pm=170`、`rules_other=566`、`cal_standard=0`、`_sqlx_migrations=14`（B1/B2/B3 规则零误删）。再次 `migrate` 恢复 `143/19/714/148`、`cal_standard=1`、`sla_rules=4`，`check-separation violations=0`。

### 19.3 阻断逐项复验（编号 / 位置 / 复现 / 影响）

探针以独立 PG18 库 `hope_qa_s3`（真实 `hope-migrate` 迁移+bootstrap、运行账号 `hope_runtime`）+ 真实 `hope-api:18457` + 独立 `hope-worker`(2s) 执行；全部业务写操作走真实 HTTP（`/auth/sessions`、`If-Match`、`Idempotency-Key`），仅时间推进用 SQL 夹具模拟（暂停/等待跨服务小时），其余数据均由真实 API 创建。

1. **`B3-S3-QA-01` 解决钟暂停区段未从已耗时排除，恢复后剩余时限被缩短（高，阻断）**
   - 位置：`crates/ticket/src/service.rs:1010-1011`（`resume_resolve_clock` 把 `service_seconds_between(started_at, now)` 作为 `extra_spent` 加到 `spent`，而 A03 已把 `started_at` 设为暂停时刻，故该段恰为暂停区段）；`crates/ticket/src/defs.rs:740-775`（A03 仅把时钟置 `paused`、写 `spent_seconds`/`started_at`，未重算或顺延 `due_at/warn_at`）；同类问题亦存在于 `crates/ticket/src/ops.rs:581`（客户退回）、`crates/ticket/src/worker.rs:65-84`（自动关闭停钟）与 `crates/ticket/src/defs.rs:979`（A11 取消停钟）对 `paused`/`verifying` 时段直接累加。
   - 复现步骤：
     1. 合同 `service_terms={"allow_pause":true}`，建 P2 工单经 A01→分派→接单→A02 至 `working`；
     2. 主办调用 `POST /api/v1/staff/actions/svc-ticket/{id}/sm0505-1-a03` → `input`，解决钟 `paused`、生成未结束 `svc_pause`；
     3. 夹具模拟暂停已跨 2 个服务小时（将解决钟 `started_at` 与 `svc_pause.starts_at` 置为 `now()-5h30m`；当前北京时间周五 21:xx，对应 16:0x→21:xx 共 2 服务小时）；
     4. 客户门户 `POST /api/v1/portal/tickets/{id}/messages` 补充材料 → `working`。
   - 预期：恢复后 `spent_seconds` 不增加（扣除暂停区段），`due_at = 恢复时刻 + 完整 P2 解决 8 服务小时`，暂停时长仅记入 `svc_pause.excluded_seconds`。
   - 实测：`status=running`，`spent_seconds=7085`，`excluded_seconds=7085`（已算未减），`due_at` 比预期提前 **7085s**（约 1.97 服务小时）。
   - 影响：合同允许的暂停越久，恢复后剩余时限越短，甚至恢复即超时；SLA 达标率、临期/超时升级、自动关闭基线与客户承诺全部失真。

2. **`B3-S3-QA-02` 暂停中解决钟仍被 Worker 判超时并升级主管（高，阻断）**
   - 位置：`crates/ticket/src/worker.rs:246-247`（`sla_alerts` 首次超时查询 `status IN ('running','paused','verifying') AND due_at <= $1`，未排除 `paused`）；叠加 `crates/ticket/src/defs.rs:772`（A03 暂停时 `due_at` 保持原 projected 值不冻结）。
   - 复现步骤：合同 `allow_pause=true` 的 P2 工单进入 `working`→主办 A03→`input`/解决钟 `paused`；把该解决钟 `due_at` 置为 `now()-1s`（等价于暂停持续到原 projected 到期）；等待 Worker 一个 tick（约 3.2s）。
   - 预期：暂停中时钟不计时、不产生超时；列表按“暂停中且未到期单独展示”（02 §3.5）。
   - 实测：工单仍 `input`、解决钟仍 `paused`，但 `breach_at=2026-12-25 21:36:08+08` 已写入，`desk_todo(node_key='svc_resolve_breach')` 生成 **2** 条（主办 `wk` + 组长 `svc`），`sys_audit` 超时审计 1 条。
   - 影响：暂停中的工单被误报超时并向主办与主管升级，产生错误考核和重复人工干预；与 QA-01 叠加形成“暂停越久越早超时”。

3. **`B3-S3-QA-03` 等待客户确认（verifying 暂止）时段仍计时/升级，客户退回后补计耗时（高，阻断）**
   - 位置：`crates/ticket/src/ops.rs:376-395`（提交方案把解决钟置 `verifying` 并冻结 `spent_seconds`，但未冻结/顺延 `due_at`）；`crates/ticket/src/ops.rs:571-590`（客户退回 `verifying→running` 时 `total = spent + service_seconds_between(started_at, now)` 把等待客户墙钟时间计入已耗时并重算更早 `due_at`）；`crates/ticket/src/worker.rs:246-247`（超时查询包含 `verifying`）。
   - 复现步骤：
     1. P2 工单 `working` 后提交解决方案 `POST /api/v1/staff/tickets/{id}/solutions` → 工单 `verify`、解决钟 `verifying`；把解决钟 `due_at` 置为 `now()-1s`（等价于等待客户期间到达原解决期限），等 Worker tick 3.2s → 检查 `breach_at` 与 `desk_todo`；
     2. 另一 P2 工单提交方案后，将 `verifying` 解决钟 `started_at` 置为 `now()-5h30m`、`spent_seconds=0`（等价于等待客户约 2 服务小时），客户 `POST /portal/tickets/{id}/feedback` `resolved=false` 退回 → 检查解决钟 `spent_seconds` 与 `due_at`。
   - 预期：按 02 §3.4.4，提交有效解决结果时暂止解决计时，等待客户确认时段“单列”不计入已耗服务时间、不触发解决超时；退回后保留暂停前已耗时（本例 0）继续累计，剩余仍为完整 P2 8 服务小时。
   - 实测：① `verifying` 下 `breach_at=2026-12-25 21:36:48+08`，`svc_resolve_breach` 待办 **2** 条（主办+主管）；② 退回后 `status=running`、`spent_seconds=6794`、`due_at` 比完整 8 服务小时预期提前 **6794s**。
   - 影响：P1–P3 解决时限（4h/8h/18h）均短于 3 工作日自动关闭窗口（27h），任何提交方案后等待客户确认或即将自动关闭的工单都会被误判超时并升级；客户退回后剩余处理时限被等待时段吞掉，SLA 与解决达标率、自动关闭前置判断均失真。

### 19.4 其余验收项实测通过（需求 / 页面 / API / 表 / 证据映射）

| 验收项 | 独立实测结果（真实探针/E2E） |
|---|---|
| 1 状态机（API-05-030/031/033/034，SM0505-1） | 仅 A01/A02/A03/A10/A11 白名单；A04–A09 默认 IAM **403** 且零副作用（状态/版本/时钟/轨迹/分派/权益指纹前后一致）；临时 allow 规则穿过 IAM 后处理器统一 **422 `05_030_STATE`** 且零副作用，删除临时规则后恢复 403；A11 按状态映射：new→A11、queued→A12、working→A13、input→A14、verify→A15，均 200 `cancelled`；已取消再 A11 422 |
| 2 SLA 阈值/预警/升级/日历/自动关闭（API-05-041～053 相关 Worker） | `svc_sla_rule` P1 15/240、P2 30/480、P3 120/1080、P4 240/2700（分钟）、`warn_rate=0.80`、标准 `allow_pause=false`；P1–P4 双钟 `warn_at`（80%）与 `due_at` 与独立标准工作日算法误差 ≤1s；合同日历（周一至周五 10:00–16:00）优先重基 `source=contract` 且 due/warn 与独立算法一致；80% 预警生成 `svc_reply_warn` 待办未误升级；到期后写入 `breach_at` 并升级主办+主管（`svc_reply_breach` 各 1、审计 1、重复 tick 幂等）；自动关闭期限=提交方案后 3 工作日 27 服务小时；`close_due=now+1s` 轮询验证不提前关闭、到期后 1.56s 关闭；`manual_confirm` 无 `close_due` 且强制到期不关闭；自动关闭幂等可重入（关闭轨迹/审计各 1，`close_type=automatic`）；**暂停/等待客户时段计时缺陷见 19.3** |
| 3 扣次与权益（API-05-005/006/007，19 张 `svc_*`） | 以生效合同 `ct_line` 为权益源：额度 1 首次核权 `covered/available=0`；同幂等键重放与新键在 `covered` 上均返回原 `scope_id`/`available`、`svc_scope` 不增行、`row_version` 不推进；第二单余额不足 **409 `05_006_RIGHT_SCOPE`**、`svc_scope=0`、`sys_audit(result=deny, code=05_006_RIGHT_SCOPE)=1`；取消释放后重核 `used_before=0` 成功；关闭后重开 `svc_scope=1`、额度仍占用（另一单仍 409），不重复扣次；`asset_required` 合同无资产核权 `disputed` revision=1，新键递增 revision=2（两行 `1|disputed`、`2|disputed`）；错误合同版本行 `excluded`、`NO_MATCHING_LINE`、不扣次 |
| 4 门户（UI-05-01～03，API-05-001～029/075/079） | 提交创建绑定会话站点且同幂等键只建一单、双钟 running、列表可见；进度视图仅公开消息/公开附件；内部备注三层不泄露：① 后端 portal view JSON 无 `INTERNAL_NOTE_SECRET`、无 solution `cause/verification`，仅含公开标记与公开附件 ID；② Nuxt BFF `/api/portal/tickets/{id}` 与 SSR `/portal/tickets/{id}` HTML 均无内部标记，公开标记存在，响应 `Cache-Control: no-store, private, max-age=0`；③ 客户直连员工 `/staff/records/svc-message` 403、`svc-attachment` 403、`svc-ticket/{id}` 404 隐藏，均无内部/公开正文泄露；披露 scope：无披露/仅 `progress` 422 `05_004_TICKET_HIDDEN` 且列表不含，`tickets` 200，撤销后 422；未授权站点登录 403，跨站点会话 422/列表不含，授权后 200；过期成员 401；跨客户 422/列表不含；评价同键重放原 `rating_id`、新键 409 `05_016_RATED`；回访 05-079 同键幂等、新键 409 `05_079_CALLBACK_DONE`；正常关闭 7 日内重开 `working`、新轮时钟 revision=2 继承耗时、`svc_scope` 不增；超 7 日 422 `05_015_NEW_TICKET_REQUIRED`；自动关闭单重开 **422 `05_015_NEW_TICKET_REQUIRED`** 且 `svc_ticket/svc_clock/svc_transition/svc_solution/svc_scope` 前后快照完全一致 |
| 5 越权与隔离（IAM + 对象范围 + 前端 403） | 只读角色 `prodadmin`（无 `svc_*` 权限）列表 403、详情 404 隐藏、A11 动作 403、建单 403、核权 403 且工单状态/版本/轨迹零变化；E2E `S-STF-403` 17/17 验证 9 路由 403 且零业务请求、按钮/导航裁剪；员工会话 `site1` 读 `site2` 工单 404 隐藏且列表不含；`entity1` 员工读 `entity2` 合同工单 404 隐藏且列表不含；无导出：GET `/staff/records/svc-ticket/export` 被 UUID 解析 400、POST `/staff/tickets/export` 404、全 12 页无导出按钮（E2E `S-STF-NO-EXPORT-CSRF` 4/4）；缺 CSRF 写请求拒绝且零写入（E2E） |
| 6 迁移与回退（0014 / `b3_ticket_rollback.sql`） | 见 19.2：两次幂等（143 表/714 规则/19 `svc_*`/148 规则，通配 0）；账号分离 `violations=0`；回退后仅删本批（124 表、0 `svc_*`、566 规则，`ct=176`/`pm=170` 及非 B1/B2/B3 规则不变）；重迁移完整恢复（143/19/714/148、标准日历 1、SLA 4），`check-separation` 通过 |
| 7 测试真实性 | 本地 Rust **92/92**、admin **242/242**、web **188/188**、E2E **21/21 场景 259/259 断言 12/12 页**；CI 三次运行 `51788892217`→`ebc0b3c`、`51789575671`→`dbf1161`、`51790236953`→`df0a1c4` 四任务均 `success`；`0 failed/0 ignored`，无跳过或伪造通过 |

- **探针统计**：`probes/probe.py` 15/15 通过（状态机）；`probe2.py` 12 项中 10 通过、2 失败（QA-01/QA-02）；`probe3.py` 29 项中 27 通过、2 失败（QA-03 两个子项）；SSR/BFF 独立层 4/4 通过。合计 60 项实测断言 56 通过、4 失败，4 项失败均归并到 19.1 的 3 项阻断。

### 19.5 非阻断观察与未测边界

- **B3-S3-OBS-01（非阻断，测试覆盖缺口）**：现有 `it_05_01`～`it_05_09` 与 E2E `S-STF-UI07-SOL-PAUSE`/`S-STF-UI08-SLA` 只断言 `paused`/`input`/`verifying` 状态、`svc_pause` 行与阶段标签，未断言跨服务小时后的 `spent_seconds`/`due_at`，也未断言暂停中/等待客户中 Worker 的 `breach_at` 与升级待办，因此 19.1 三项阻断未被测试拦截；修复时需补对应回归断言（建议覆盖暂停恢复、暂停中 tick、verifying tick、客户退回四类）。
- **B3-S3-OBS-02（非阻断，隐藏策略）**：无权限/跨站/跨主体读取单对象返回 404 隐藏而非 403（列表/动作/建单为 403），不泄露存在性；E2E 证明前端无权限直访 403 且零业务请求，按隐藏策略可接受，记录备查。
- **B3-S3-OBS-03（未决跨批边界，非本轮阻断）**：`ct_disclosure` 授予/收回接口仍未建（TBD-49），本轮披露 scope 的准入/撤销由 SQL 夹具置数后用真实门户接口验证生效；`asset_id/env_id/release_id` 仅提示性 UUID、跨批权益表 07.17/07.18 属 B4、CT-13 知识链路属 B5、外部投递属 B6，均照 PROGRESS 边界不判通过。
- **未测项**：性能压测未做（按指令）；未做生产部署/高可用/备份恢复演练；未对 79 个接口逐一做负向穷举（主流程与任务指定风险点均已真实探针/E2E 覆盖）；附件仅验证门户可见性白名单与元数据，未接真实 OSS 下载链路。
- **状态与后续**：`docs/PROGRESS.md` 未改，S3 两行仍为「待验收」；本轮未改实现代码、未合并 main、未打 tag、未部署。建议修复 19.3 三项后由 05 复跑本目录探针（重点 4 条失败断言）及迁移/E2E 回归，再评估转「已验收」。

## 20 B3 S3 模块 05 工单管理 SLA 阻断独立复验（通过：3 项阻断全部关闭，可转「已验收」）

> 复验日期：2026-12-25（北京时间）
> 验收人：05 独立质量与安全（只读审查，未修改被测实现；仅追加本节 `docs/QUALITY.md`，并按指令将 `docs/PROGRESS.md` S3 前后端两行由「待验收」转「已验收」）
> 复验对象：`origin/b3/ticket-frontend` HEAD `3c68231f812364d729c7d43515d777387453b7b6`（合并 `b3/ticket-sla-fix` `edbe60d`，含修复提交 `0a9f890`；`gitDirty=false`）
> 对照基线：`b3/ticket-sla-fix`=`edbe60dd4b9aab0156ea4b47003117b1e400d57a`；`main`=`d8f85aa325d5994daf82c9f2ca3b8ab6e5251560`（未合并 main、未打 tag、未部署）
> 验收依据：同 §19（02 正式需求 §3.4.3/§3.4.4/§3.5、SRS §19、TECH §17.12、PRODUCT §10.6、QUALITY §19）
> 独立证据归档：`/home/trae/b3-qa-evidence/s3-reverify/`（`probe_sla_reverify.py`、`probes/probe.py`/`probe2.py`/`probe3.py`、`logs/*.log`、`probes/sla-reverify.json`、`probes/part2-sla.json`、`probes/part3.json`）；04 证据：`/home/trae/b3-ticket-sla-frontend-evidence/`

### 20.1 结论

**通过。目标版本 `3c68231` 的 3 项高等级阻断 `B3-S3-QA-01`～`03` 全部关闭，`B3-S3-OBS-01` 测试覆盖缺口已补齐并有独立实测；无残余阻断，S3 前后端可转「已验收」。** 本轮以全新隔离 PG18.7 + HEAD 真实编译 `hope-api`/`hope-worker` 按 §19 原始探针逐条复测（未只看新增测试），并覆盖暂停/等待客户各跨 2 个服务小时后的 `spent_seconds`、`due_at`、`svc_pause.excluded_seconds` 及 Worker 对 `paused`/`verifying` 不写 `breach_at`、不生成升级/预警待办；后端相对 `b3/ticket-sla-fix` 零差异，`PROGRESS.md` 复验前 S3 两行仍为「待验收」。压测按指令未做。

| 阻断编号 | 等级 | 本轮结论 | 独立探针实测摘要 |
|---|---|---|---|
| `B3-S3-QA-01` | 高 | **关闭** | A03 暂停后夹具跨 2 服务小时（起点北京时间 16:00，区间服务秒恰 7200），门户补充恢复：`status=running`、`spent_seconds=0`、`due_at=2026-12-28 17:00+08`（恢复时刻 + 完整 P2 8 服务小时，误差 0.0s）；`svc_pause.ends_at` 已闭合且 `excluded_seconds=7200`；补充保留前段场景（暂停前已耗 3600s）恢复后 `spent_seconds=3600`、`due_at=恢复+剩余 7 服务小时`（误差 0.0s）、`excluded_seconds=7200` |
| `B3-S3-QA-02` | 高 | **关闭** | `input` 暂停状态将解决钟 `due_at` 与 `warn_at` 均置为 `now()-1s` 后等待 Worker（2s 周期）多 tick：`breach_at` 为空、`desk_todo(svc_resolve_breach)` **0** 条、`svc_resolve_warn` **0** 条、`sys_audit(svc_clock.breach)` **0** 条；工单仍 `input`、解决钟仍 `paused` |
| `B3-S3-QA-03` | 高 | **关闭** | ① 提交方案进入 `verifying` 后 `due_at`/`warn_at` 过期并多 tick：`breach_at` 为空、升级/预警待办与超时审计均 **0** 条、等待客户区段单列 `svc_pause(kind='verify')` 且未闭合；② 等待客户跨 2 服务小时后客户退回：`status=running`、`spent_seconds=0`、`due_at=退回+完整 P2 8 服务小时`（误差 0.0s）、`svc_pause.excluded_seconds=7200` 且 `ends_at` 闭合；补充保留前段场景（等待前已耗 3600s）退回后 `spent_seconds=3600`、`due_at=退回+剩余 7 服务小时`（误差 0.0s）、`excluded_seconds=7200` |
| `B3-S3-OBS-01` | 非阻断（测试覆盖缺口） | **关闭** | 独立探针覆盖上述暂停/等待各跨 2 服务小时的 `spent_seconds`/`due_at`/`svc_pause.excluded_seconds` 与 Worker 负向；Rust 新增 `it_05_10`/`it_05_11` 与 6 项 `sla` 单测实跑通过；04 E2E 新增 15 项 OBS-01 断言全过（见 20.2） |

### 20.2 独立环境、静态核对与门禁实测

- **环境**：全新隔离 PG18.7 集群 `/tmp/qa-s3-reverify/pgdata`（`127.0.0.1:55477`，`initdb` 新建，`hope_migrator` 迁移/DDL、`hope_runtime` 运行账号；`check-separation`：`migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`）；Rust `1.100.1`（`RUSTUP_TOOLCHAIN=stable`，`CARGO_TARGET_DIR=/tmp/qa-s3-reverify/target`）；真实编译 `hope-migrate`、`hope-api`（`127.0.0.1:18477`）、独立 `hope-worker`（2s 周期）；被测树 HEAD `3c68231` 干净（`git symbolic-ref -q HEAD`=`refs/heads/b3/ticket-frontend`）。
- **静态与基线核对**：
  - `git diff --stat b3/ticket-sla-fix..HEAD -- crates apps/api apps/worker apps/migrate migrations scripts` 输出为空（后端 crate、API/Worker/Migrate、迁移与脚本相对 `b3/ticket-sla-fix` **0 行差异**）；全量差异仅 6 个文件：`apps/admin-web/src/lib/ticketLogic.ts`、`TicketSlaMonitorView.vue`、`ticketLogic.spec.ts`、`apps/admin-web/scripts/e2e-b3-ticket-staff-b.mjs`、`docs/PRODUCT.md`、`docs/PROGRESS.md`（未改后端）。
  - 复验前 `git show HEAD:docs/PROGRESS.md` 第 28/29 行 S3 后端与前端状态均为「待验收」；`main` 仍为 `d8f85aa`，无新增 tag。
  - 迁移 15 个文件连续执行两次均幂等；`tables=143`、`svc_sla_rule=4`、`iam_rule(svc_*)=148`、`svc_*` 通配规则 `0`、`_sqlx_migrations=15`。
- **Rust 门禁**（`/home/trae/b3-qa-evidence/s3-reverify/logs/rust-test.log`）：`cargo build --offline -p hope-migrate -p hope-api -p hope-worker` 通过；`cargo test --offline --workspace --jobs 3` **97 passed / 0 failed / 0 ignored**（集成 52：b1 8、b2 19、b3 6、b3_project 8、b3_ticket 11，含 `it_05_10_sla_time_account_pause_verifying_and_worker`、`it_05_11_sla_regression_thresholds_warn_calendar_auto_close_boundary`；单元 45，含 6 项 `sla::tests`）。
- **§19 原始探针逐条复测**（适配仅替换端口/库路径与输出目录，未削弱任何断言）：
  - `probe.py`（状态机/初始化）**15/15** 通过；`probe2.py`（SLA/暂停/自动关闭）**12/12** 通过（§19 时为 10/12，失败 2 项为 QA-01/QA-02）；`probe3.py`（权益/门户/隔离/评价/重开）**29/29** 通过（§19 时为 27/29，失败 2 项为 QA-03 两个子项）。合计 **56/56**（§19 时 56/60，4 项失败全部关闭），日志 `logs/probe1.log`、`logs/probe2.log`、`logs/probe3.log`。
  - 独立专项探针 `probe_sla_reverify.py` **16/16** 通过（`logs/probe-sla-reverify.log`、`probes/sla-reverify.json`），覆盖 20.1 全部数值断言，并回归 `running` 80% 预警、超时升级幂等（主办+主管各 1、审计 1）与 Worker 自动关闭（`close_type=automatic`、单条关闭轨迹）。
- **前端展示修正与 04 证据核对**：`ticketLogic.ts` 新增 `isClockAccruing` 仅 `running` 计时/判超时/预警，`paused`/`verifying`/`stopped` 停表冻结已耗与 `due_at`、历史 `breach_at` 如实保留，摘要「计时中」与底部超时提示收口，与后端 `sla.rs::is_accruing` 一致；`TicketSlaMonitorView.vue` 增加冻结剩余提示与策略说明。04 门禁证据 `gates/typecheck-all.log`、`vitest-all.log`（admin 30 文件 243 项、web 20 文件 188 项全过）、`build-all.log`、`check_docs.log`、`sha256sums.log` 均通过；`e2e-results.json` 记录 `gitCommit=3c68231f812364d729c7d43515d777387453b7b6`、`gitDirty=false`，**21/21 场景、274/274 断言、12/12 页**，其中 B3-S3-OBS-01 **15/15** 断言全过；`ci/run-51802365154.json` 记录 head 与 HEAD 一致、`completed/success` 四任务全过。说明：本轮独立实测为服务端黑盒探针 + Rust 全量测试 + 静态差异/前端代码核对，浏览器 E2E 为复核 04 证据（gitCommit 与 HEAD 一致），未重复驱动 Chrome。

### 20.3 残余边界与状态

- **B3-S3-OBS-01 已关闭**：03 补充 `it_05_10`/`it_05_11` 与 `sla` 单测，04 补充 15 项真实 E2E 断言；本轮独立探针再次覆盖暂停/等待客户跨 2 服务小时及 Worker 负向，不再列为测试覆盖缺口。
- **仍保留的非阻断/未测项**：`B3-S3-OBS-02`（隐藏策略 404）与 `B3-S3-OBS-03`（`ct_disclosure` 接口 TBD-49、跨批权益/知识/外部投递）维持 §19 登记；性能压测、生产部署/高可用/备份恢复演练未做（按指令）；未对 79 个接口逐一负向穷举。
- **状态**：按指令将 `docs/PROGRESS.md` S3 后端与前端两行由「待验收」转「已验收」（验收人 05，验收日期 2026-12-25，依据本节 §20）；批次行「签约与履约」仍为「进行中」（§19 剩余财务/资产/跨模块端到端待 B4/B6）；未合并 main、未打 tag、未部署。

## 21 B3 S2 最小补丁批次独立复验（`b3/project-patch` @ `92d2d6f`；通过，可转「已验收」）

> 复验日期：2026-12-25（北京时间；实测跨至 2026-12-26 00:02）
> 验收人：05 独立质量与安全（只读审查，未修改被测实现；仅追加本节 `docs/QUALITY.md` 并更新 `docs/PROGRESS.md` 本批对应行）
> 复验对象：`origin/b3/project-patch` HEAD `92d2d6f6c25792e0687b67034a7ccee98ca8bda3`（实现提交 `813dd7d25bbfe969130aa681fc2036b3d0652f5a`；`92d2d6f` 仅文档对齐 D-014～D-016 与 P0-3 A 五组范围/已执行子集）；基线 `5b342a9`（`b3/project-frontend`）
> 依据：`docs/PROJECT.md` D-014～D-016（P0-3 A 本批执行范围）、`docs/TECH.md` §16.13、`docs/QUALITY.md` §18 遗留清单
> 独立证据归档：`/home/trae/b3-qa-evidence/s2-patch-reverify/`（`probes/probe.py`、`probes/probe.log`、`probes/probe-results.json`、`probes/migration-drill.log`、`probes/rust-gates.log`、`probes/docs-gates.log`、`ci/`）

### 21.1 结论

**通过。本批无残余阻断，可转「已验收」。** 按 A 口径以隔离 PG18 + 真实 `hope-api` 黑盒探针逐项实测，**130/130 断言通过**（未依赖 03 自述与新测试是否通过）；迁移 0015 独立演练 **50/50 断言通过**；Rust `fmt/clippy/build/test` 全绿 **78 项**；文档与需求归档校验通过；CI `51808212626`（实现 `813dd7d`）与 `51809252401`（HEAD `92d2d6f`）四任务 `success`；本分支改动未触及 S1/S3 已验收代码与结论。另记录 4 项非阻断观察（见 19.4），均不阻断本批验收。

| 复验重点 | 结果 | 独立探针实测摘要 |
|---|---|---|
| ① 风险误录解除与受控枚举 | **通过** | `04_006_SEVERITY`/`04_008_SEVERITY` 未知值 422；`阻断/critical/blocker` 阻断 A03/上线，`高/high` 非阻断；解除资格限责任人/项目经理/交付主管（其余成员/非成员/销售均 403 且零副作用）；`If-Match` 缺 428/旧 412；`reason` 必填；重复解除 422 `04_006_STATE`；`closed_by/resolution_note/closed_at`、`pm_event(risk_closed)`、`sys_audit` 留痕且手机号脱敏；`archived` 项目 409 `04_006_GUARD` |
| ② `ended` 后 017/014 与 029 提示 | **通过** | 终止前 017 200；A13 终止后 017 422 `04_017_ROUND`、014 422 `04_014_ROUND`（均提示项目已终止），`pending`/`row_version`/`decided_at` 不变，事件/整改任务/明细零新增；终止事件 `facts.pending_acceptances=1/2/0` 与 `warning` 正确；未终止项目 014 仍可 200 `passed` |
| ③ 018 交期与 016 确认/退回 | **通过** | 018 返回 `ends_on=2027-04-15`、`original_ends_on=2027-03-31`、`plan_end=2027-03-31`，`milestones` 仅本项目公开字段（注入他项目里程碑被过滤）；无 `change` scope 409 `04_018_DISCLOSURE`；016 缺 428/旧 412；退回不替换 `plan_end`、确认替换为 `2027-04-15` 且项目版本 +1，事件/审计基线 `plan_end_from/to/replaced` 正确 |
| ④ 缺失字段、脱敏、游标分页 | **通过** | 15 类 `pm_*` 资源列表/详情补齐字段逐表核验；`pm_event` `body/changes` 接 `redacted_value`（空格手机号/邮箱、敏感键 `phone/email/secret` 掩码；`field_modes` 隐藏 `rights` 时不派生 `scopes`）；60 条隐藏任务前置跨 2 批，`limit=2` 三页 2/2/1 不空页不短页无重漏，`limit=100` 取全 5 条；52 隐藏项目前置返回唯一可见项目；带 `project_id` 过滤游标正常；非法游标 400 `04_065_CURSOR`、`limit=0` 422 `04_065_FILTER` |
| ⑤ 成员与披露 scope 维护鉴权 | **通过** | 规则仅 `project_service` `pm_project/member`（`self_and_collab`）；经理/交付主管 200，普通成员/非成员/销售/客户 403；`If-Match` 缺 428/旧 412（增改删）；`all/*/未知/混用/双 ID/无 ID` 均 422；员工手传 scope 422；跨客户 403、停用成员 422 `04_061_MEMBER`；去重规范顺序；重复有效成员 409 `04_061_DUPLICATE`；无变化 422 `04_061_EMPTY`；跨项目路径 404；删除物理移除并留痕；撤权后门户 017 立即 422；`/auth/me` 含 `API-04-095/096/097` |
| ⑥ 迁移 0015、账号分离、S1/S3 边界 | **通过** | 两次 `migrate` 幂等；0015 回退 `574→566` 规则、`178→170` pm 规则、两列 `2→0`、0012/0013 保留；重迁移恢复；`b3_project_rollback` 后 `pm` 表 0/规则 0、`ct=176/cms_site=13/cms_%/crm_%=127/总 396` 不变；再迁移全恢复；运行账号 DDL `CREATE/ALTER` 均拒绝；`check-separation violations=0`；API 仅用 `DATABASE_URL` 启动；diff 未触及 `crates/contract`、`crates/iam`、`crates/ticket`、`apps/admin-web`、`apps/web`、`docs/requirements`、0012/0013；仅 `b1_integration` 回退断言随 0015 由 170→178 |

### 21.2 独立环境与门禁实测

- **环境**：隔离 PG18 集群 `/tmp/qa-s2patch-pgdata`（`127.0.0.1:55441`；`hope_migrator` 与 `hope_runtime` 分离，`check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`）；Rust `1.100.1`（`RUSTUP_TOOLCHAIN=stable`、`CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/home/trae/cc`）；真实 `hope-api`（`/tmp/qa-s2patch/target/debug/hope-api`，`127.0.0.1:18093`，仅注入运行账号 `DATABASE_URL`，未注入 `MIGRATE_DATABASE_URL`）；独立库 `hope_qa_drill`（迁移演练）与 `hope_qa_probe`（黑盒探针，`hope-migrate migrate` + `bootstrap-admin` + `check-separation` 后启动）。被测树 `92d2d6f` 干净（复验期间未改实现）。
- **Rust 门禁**（`probes/rust-gates.log`）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --all-features -- -D warnings` `rc=0`；`cargo build --workspace --all-targets` `rc=0`；`cargo test --workspace --all-features -- --test-threads=4` **78 passed / 0 failed**（单元 36：core 15、contract 10、crm 5、iam 2、settings 1、delivery 3；集成 42：`b1_integration` 8、`b2_integration` 19、`b3_integration` 6、`b3_project_integration` 9）。
- **文档门禁**（`probes/docs-gates.log`）：`python3 scripts/ci/check_docs.py` `rc=0`；`docs/requirements` `sha256sum -c SHA256SUMS.txt` `rc=0`。
- **CI 独立核对**（`ci/`）：运行 `51808212626` head `813dd7d` `completed/success`（jobs 接口本次遇匿名限流，仅核对 run 元数据）；最新运行 `51809252401` head `92d2d6f` 四任务 `文档与基线检查`、`探测业务目录`、`Rust（格式、静态检查、构建、迁移校验、测试）`、`Node（类型检查、测试、构建）` 均 `completed/success`；本地已独立复跑对应 Rust 门禁与迁移/账号分离。
- **迁移 0015 与回退演练**（`probes/migration-drill.log`，50/50）：首次迁移 15 个文件、124 表、18 张 `pm_*`、574 条规则（`pm_*` 178、`ct_*` 176、`cms_site` 13、`cms_%/crm_%` 127），`pm_risk.closed_by`（uuid）与 `resolution_note`（text）存在，0015 规则 2 条 `all_authorized` + 6 条 `self_and_collab`（含 `member`、A04、A10～A13），`pm_*` 规则无重复；二次 `migrate` 幂等；执行 `scripts/db/b3_project_patch_rollback.sql` 后规则 574→566、`pm_*` 178→170、两列 0、0012/0013 记录保留、表仍 124、`ct=176`/`cms_%/crm_%=127` 不变；再 `migrate` 恢复 574/178/两列 2/0015 记录 1；执行 `scripts/db/b3_project_rollback.sql` 后 `pm_*` 表 0、`pm_*` 规则 0、总规则 396、`ct=176`、`cms_site=13`、`cms_%/crm_%=127`、0012/0013/0015 记录均移除；再 `migrate` 全恢复（124 表、18 pm 表、574 规则、178 pm 规则、0015 一次）且 `check-separation` 通过；运行账号执行 `CREATE TABLE`/`ALTER TABLE` 均被拒。
- **S1/S3 边界**：`git diff --name-status 5b342a9..92d2d6f` 仅 `apps/api/src/{handlers/project.rs,routes.rs}`、`apps/api/tests/{b1_integration.rs,b3_project_integration.rs}`、`crates/core/src/permissions.rs`、`crates/delivery/src/{lib,models,portal,query,service}.rs`、`docs/{PROGRESS,PROJECT,TECH}.md`、新增 0015 迁移/回退与 `scripts/db/b3_project_rollback.sql`；未改 `crates/contract`、`crates/iam`、`crates/ticket`（S3 尚未开始）、`apps/admin-web`、`apps/web`、`docs/requirements` 及 0012/0013 迁移；`b1_integration` 仅将回退前 `pm_*` 规则断言由 170 改为 178（0015 增补 8 条）；S1/S3 既有验收结论与 `docs/QUALITY.md` §18 未被改写；S1/S2 相关集成与合同单测全绿。

### 21.3 六项复验重点实测（真实 API 黑盒探针）

探针 `probes/probe.py` 全部业务写操作走真实 HTTP（`/auth/sessions`、`If-Match`、`Idempotency-Key`、CSRF），仅账号/合同/项目/审批/部分数据前置夹具用 SQL 构造；结果见 `probes/probe-results.json`（130/130）。

1. **风险误录解除与受控枚举**
   - 枚举：风险 `severity=自定义高危` → 422 `04_006_SEVERITY`；缺陷 `severity=未知严重度` → 422 `04_008_SEVERITY`；`阻断`/`critical`/`blocker` 创建 200 且阻断 A03（409 `04_024_GUARD`）/上线申请（409 `04_009_CHECKLIST`）；`高`/`high` 创建 200 且不阻断（关闭阻断风险后 A03 200、上线申请 200）。
   - 资格与零副作用：普通项目成员 `pm3`（已入项目 `pm_member`）、非成员 `observer`、`sales` 解除均 403 `FORBIDDEN`，风险 `closed_at=NULL`、`row_version=1`、`risk_closed` 事件 0；责任人 `pm2`、项目经理 `pm`、交付主管 `lead`（经理链上级）分别 200。
   - 协议与留痕：旧 `If-Match` 412 `STALE_VERSION`、缺 `If-Match` 428 `VERSION_REQUIRED`、空 `reason` 422 `INVALID_FIELD`；责任人解除 200 返回 `status=closed`、`closed_by`、`resolution_note`、`closed_at`、`row_version+1`、`action_code=sm0410-1-a02`、`history_id`；同幂等键重放 200 同形且 `pm_event`/`sys_audit` 各仍 1 条；新键重复解除 422 `04_006_STATE`；DB `closed_by/resolution_note/closed_at` 落库；`pm_event(risk_closed)` 含 `from=open/to=closed/owner_id/severity/closed_by/action_code/history_id/resolution_note`；`sys_audit(pm_risk.sm0410-1-a02, allow)` `changes.after` 含 `closed_by/from/to/resolution_note` 且手机号脱敏为 `138****8000`（无明文）；`archived` 项目风险解除 409 `04_006_GUARD`。

2. **项目 `ended` 后门户 017/014 与 `pending_acceptances`**
   - `review` 项目加客户披露成员（四 scope）→ 发起验收 200（`reviewer_id` 冻结为该客户成员）→ 017 查看 200 `pending`；A13 终止 200 `ended`，终止事件 `facts.pending_acceptances=1`、`pending_acceptance_warning` 含“未决验收轮次”。
   - 终止后 017 → 422 `04_017_ROUND`“项目已终止”；014 确认（合法轮次/明细/`If-Match`）→ 422 `04_014_ROUND`“项目已终止”；验收仍 `pending`、`row_version` 与 `decided_at` 不变、明细 `passed` 未写、`pm_event`/`pm_task` 数量不增（零副作用）。
   - 无未决轮次项目终止 `pending_acceptances=0` 且 `warning=null`；SQL 夹具 2 条 `pending` 项目终止 `pending_acceptances=2` 且 `warning` 非空；未终止项目 014 正常 200 `passed`（门禁不误伤）。

3. **变更 018/016 交期回传**
   - 087 变更详情补齐 `before_spec`/`after_spec`/`delta`；018 客户（仅 `change` scope）返回 `ends_on=2027-04-15`、`original_ends_on=2027-03-31`、`plan_end=2027-03-31`，`milestones` 仅含本项目 M1 且键集严格为 `{id,code,title,due_on,result}`（SQL 注入他项目里程碑 UUID 被过滤）；仅 `progress` 成员 018 → 409 `04_018_DISCLOSURE`。
   - 016 缺 `If-Match` 428、旧 `If-Match` 412 且状态/交期不变；退回（CH2）200 `status=draft`、`plan_end_replaced=false`、`plan_end` 保持 `2027-03-31`、DB 不变、`pm_event(change_returned)` 与审计基线 `plan_end_replaced=false`；确认（CH1）200 `status=running`、`ends_on=2027-04-15`、`previous_plan_end=2027-03-31`、`plan_end=2027-04-15`、`plan_end_replaced=true`，DB `plan_end` 替换且项目 `row_version+1`，`pm_event(change_confirmed)` 与 `sys_audit(pm_change.portal_decision)` 基线 `plan_end_from/to/replaced` 正确。

4. **缺失字段、`pm_event` 脱敏、游标分页**
   - 逐表核验：`059` 项目列表 `manager_id/plan_start/plan_end` 与详情 `target/early_limit`；`060` `quantity/scope/released_at`；`061` `member_id/role/rights/starts_at/ends_at/employee_name/member_name/scopes`；`080` `spec`；`081` `criteria/weight/baseline_on`；`082` `detail/criteria/reason`；`065` `owner_id/planned_hours/progress/start_on`；`067` `worked_on/hours/content/approved_by/billable`；`070` 缺陷字段；`071` 上线字段；`073` 验收字段；`075/093` 事件 `body/changes/published/happened_at`；`076` 明细 `passed/issue/fix_task_id`；`086` 风险字段；`087` 变更字段均存在且值正确。
   - `pm_event` 详情/列表对 `body`、`changes` 调用 `redacted_value`：`body="联系人 13800138000 / test@example.com ..."` 输出为 `138****8000 / t***@example.com`；`changes` 的 `phone=138****8000`、`email=t***@example.com`、`secret=[REDACTED]`、`note` 内空格手机号 `139****9000`，均无对应明文；`pm_member` 临时将 `project_service` 列表规则 `field_modes` 设为隐藏 `rights` 时，响应不派生 `scopes`（不绕过裁剪），随后恢复规则。
   - 分页：60 条隐藏任务（`updated_at` 较新）前置、5 条可见任务较旧；受限账号 `pm-task?limit=2` 三页返回 2/2/1 条可见、`has_more` 依次 `true/true/false`、末页 `next_cursor=null`，跨页无重复/漏项且全部为可见项目；`project_id` 过滤 + 游标第 1 页 2 条；`limit=100` 一次返回 5 条且 `has_more=false`；52 个隐藏项目前置时 `pm-project?limit=2` 返回唯一可见项目（不空页/不短页）；非法游标 400 `04_065_CURSOR`、`limit=0` 422 `04_065_FILTER`。

5. **成员与披露 scope 增删改鉴权**
   - 规则：`pm_project/member` 仅 `project_service` 1 条且 `self_and_collab`；`/auth/me`（`pm`）含 `API-04-095/096/097`。
   - 新增：经理 `pm` 与交付主管 `lead` 200；员工成员 `rights={"scopes":["all"],"source":"manual"}`；普通项目成员 `pm3`、非成员 `observer`、`sales`、客户身份均 403 且未落库；缺 `If-Match` 428/旧 412；客户成员 `all`/`*`/未知/数组与布尔混用/双 ID/无 ID 均 422；员工成员手传 scope 422；非本项目客户成员 403；停用客户成员 422 `04_061_MEMBER`；合法新增 `['change','progress','progress']` 200 去重规范为 `["progress","change"]` 且 `scopes` 四布尔正确；客户/员工重复有效成员均 409 `04_061_DUPLICATE`。
   - 修改：普通成员/非成员/销售 403 且 `rights` 未变；缺 428/旧 412；客户 scope `all` 422、员工改 scope 422、无变化 422 `04_061_EMPTY`；经理与主管改 scope/布尔开关 200 且 `rights` 与 `scopes` 一致；跨项目路径 404 且未改。
   - 删除与撤权：普通成员 403 记录仍在；缺 428/旧 412；经理/主管 200 `deleted=true` 且物理移除；`pm_event(member_added/updated/removed)` 与 `sys_audit` 留痕存在；成员新增后客户 017 200，PATCH 撤回 `acceptance` 后 017 立即 422 `04_017_ROUND`，DELETE 后 017 立即 422 `04_017_ROUND`，门户项目列表不再含该项目。

6. **迁移 0015 与 S1/S3 边界**：见 19.2。

### 21.4 非阻断观察、残余与未测项

- **残余阻断：0 项。**
- **OBS-19-01（非阻断，文档/错误码口径）**：风险解除传入未知动作码 `sm0410-1-a99` 实测 **403 `FORBIDDEN`**（鉴权层先于服务端动作分支拒绝，fail-closed、零副作用），与 `docs/TECH.md` §16.13.1“动作编码未知同码（422 `04_006_STATE`）”措辞不一致；建议后续统一文案或在鉴权前做受控动作白名单校验。不影响 A 口径安全与状态正确性。
- **OBS-19-02（非阻断，动作码与派生状态一致性）**：`due_on=2026-12-20` 的逾期风险用 `sm0410-1-a02`（未逾期）解除被接受 200，事件 `from=overdue`、`action_code=sm0410-1-a02`，派生状态与留痕正确但动作标签与派生状态未强制匹配；建议后续批次按 `due_on` 强制 a02/a03 匹配。
- **OBS-19-03（非阻断，共享脱敏能力边界）**：`pm_event.body` 自由文本中紧邻中文的手机号（如“联系电话13800138000”）与任意 token 字符串（如“secret-token-123”）未被共享 `hope_core::redact_text` 识别，输出仍含明文；`changes` 敏感键与空格分隔手机号/邮箱均正确掩码。本批按 D-016 仅要求接入既有 `redacted_value`，该边界属核心脱敏既有能力（影响所有审计/日志文本），建议另立专项评估增强中文语境/任意凭据模式识别，不阻断本批。
- **未测/未变更项**：前端未重跑（本分支 `apps/admin-web`/`apps/web` 零差异，S1/S2 前端已验收证据沿用 §18，S1/S3 结论未改）；S3 工单模块未开始；压测、真实 OSS/Worker、生产迁移/回退未执行（须另批）；B4/B5 及 D-016 未纳入本批的 013 变更可发现/展示、项目状态历史、计划修正接口继续排队，不判通过。

### 21.5 状态与交付

- 按指令将 `docs/PROGRESS.md` 本批（`b3/project-patch` 最小补丁后端）行由「待验收」转「**已验收**」并更新文首北京时间；S1/S2/S3 既有验收结论未改。
- 本轮仅追加 `docs/QUALITY.md` §21 并更新 `docs/PROGRESS.md` 本批行；未修改实现代码、未合并 main、未打 tag、未部署；证据目录 `/home/trae/b3-qa-evidence/s2-patch-reverify/`。

## 22 B4 S1 模块 06 应收与收款核销前后端独立验收（通过：0 阻断，可转「已验收」）

> 验收日期：2026-12-26（北京时间）
> 验收人：05 独立质量与安全（只读审查，未修改被测实现；仅追加本节 `docs/QUALITY.md`，并按指令将 `docs/PROGRESS.md` B4-S1 前后端两行转「已验收」、关闭 `B4-S1-FE-B01`）
> 被测树：`origin/b4/frontend` HEAD `bc21c8267ef64e522b2a4a27ddf5a9d39d124560`（合并 `origin/b4/backend` `e1e667891eb022389b3baf1563f799163ede93b2`；独立核对 `git diff origin/b4/backend HEAD -- apps/api crates migrations scripts/db apps/worker docs/TECH.md` **0 行差异**）；分支 `b4/frontend`，未合并 main、未打 tag、未部署
> 验收依据：`docs/PRODUCT.md` §11（含 B4M6 与 §11.9 范围边界）、`docs/TECH.md` §18、`docs/PROJECT.md` D-018/D-019、`docs/QUALITY.md` §20/§21
> 独立证据归档：`/home/trae/b4-s1-reverify-evidence/`（`probes/probe.py`、`probes/setup_fixtures.py`、`probes/ui_check.mjs`、`probes/api-probe-results.json`、`probes/ui-results.json`、`logs/*.log`）

### 22.1 结论

**通过。B4-S1 前后端 6 项重点复验与迁移/文档/前端不伪造全部实测通过，无阻断项，B4-S1 前后端两行可转「已验收」。** 本轮未复用 04 的 E2E 结果作为独立结论：以全新隔离 PG18.7 + 真实编译 `hope-api`（仅运行账号 `DATABASE_URL`）建立独立黑盒探针，全部业务写操作走真实 HTTP（`/auth/sessions` Cookie+CSRF、`If-Match`、`Idempotency-Key`），仅合成账号/客户/合同/审批/跨主体/60 条分页前置夹具用 SQL 构造（已在探针源码披露）；另用真实 Chrome 驱动真实 Vite 构建的六页做 27 项 UI 断言（无路由 mock）。

| 重点复验项 | 结果 | 独立实测摘要 |
|---|---|---|
| 1 计划取消三项修复 | **通过** | 无变更 **409 `06_024_GUARD`**；仅高版本 `locked` **仍 409 `06_024_GUARD`**；V2 生效后 **200** 返回 `cancelled`、`action_code=sm0602-1-a02`、`row_version=2`、`history_id=sys_audit.id`、审计 `after.status=cancelled`，无新增应收；`booked` 取消 **422 `06_024_STATE`**；普通财务 **403 `FORBIDDEN`** 且零副作用；真实 UI 401→409 提示→V3 生效后 200 刷新「已取消」闭环 |
| 2 客户预收跨合同审批 | **通过** | `contract_id=NULL` 认领跨合同核销缺省/动作不符/对象不符/版本过期/提交人不符/资源类型不符均 **422 `06_008_APPROVAL`** 且零核销、审批未消费；有效审批 200 一次性消费（`consumed_by=操作人`）、重放同 `allocation_ids` 不双记、复用已消费审批 **422 `06_008_APPROVAL`**；认领 600→应收 partial/outstanding 400、分摊行/台账一致、无退款行；非空合同跨合同同规则、同合同免批、跨客户混配 409 回滚 |
| 3 S1 六页权限/掩码/412/幂等/分页/反核销 | **通过** | 真实 API 黑盒 **151/151** 断言通过；真浏览器六页 **27/27** 通过；角色（财务/财务主管/销售 A/B/审计/跨主体）列表范围、404 隐藏、403 越权、默认掩码、`field_modes=full`、缺 If-Match 428/过期 412、幂等重放与 `KEY_CONFLICT`、64 条游标 4 页遍历与游标/筛选错误码、反核销负向行与原单/认领/应收/分摊行勾稽、全库勾稽 SQL 不一致 0 |
| 4 迁移 0015 幂等/账号分离/回退重建 | **通过** | 全新库 `migrate` 两次幂等（16 迁移/168 表/25 `fin_*`/185 `fin_*` 规则/24 条 `sys_file|sys_upload` 规则/通配 0）；`check-separation`：`runtime_ddl=false violations=0`，运行账号 `CREATE TABLE` 被拒；回退后 143 表/0 `fin_*`/0 `fin_*` 规则/15 迁移/非本批规则 md5 不变；重迁移完整恢复；初始化脚本 profile 关联、重复账号拒绝与审计、064/089 真实可达、猜测 POST 404 且零建档 |
| 5 D-018/D-019 与待决策项 | **通过** | 全仓（docs/scripts/migrations）`D-015` 0 处；`PROJECT.md` 决策行 16 条无重号，`D-018`/`D-019` 各 1 条定义（引用除外）；`TBD-77～92` 全部在文档可查（计数 7～21 不等）；`B4-P0-1～4` 均有据（计数 4～12） |
| 6 前端不得伪造范围外入口 | **通过** | 六页静态扫描 + 真浏览器可交互元素扫描（button/a/tab/menu）均无退款/开票/发票/对账/结算单/导出/回签/线下签署入口；六页网络请求无 `refund|invoice|statement|export|offline|sign` 端点；财务菜单严格 6 项；新建资金账户提交禁用零写请求；受控下载均为真实文件接口；后端未挂载 S2/S3 路由（API-06-010～020 中退款/开票/对账类无路由） |

### 22.2 独立环境与门禁实测

- **环境**：全新隔离 PostgreSQL 18.7 集群（`initdb` 新建于 `/tmp/qa-b4-s1/pgdata`，`127.0.0.1:55488`；`hope_migrator` 迁移账号 + `hope_runtime` 运行账号）；Rust stable `1.100.1`（`RUSTUP_TOOLCHAIN=stable`，`CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/home/trae/cc`）；Node `v24.24.0` / pnpm `10.12.4`；真实编译 `hope-migrate`/`hope-api`（`127.0.0.1:18488`，仅注入运行账号 `DATABASE_URL`）；真实 Vite 开发服务（`127.0.0.1:15184`，代理真实 API，无 `page.route` mock）；Chrome 真浏览器（Playwright-core，headless）。
- **文档与基线门禁**：`python3 scripts/ci/check_docs.py` 通过；`docs/requirements` `sha256sum -c SHA256SUMS.txt` 全部 OK（详见本轮修改后复跑记录）。
- **Rust 门禁**（`logs/clippy.log`、`logs/rust-test.log`）：`cargo fmt --all -- --check` 通过；`cargo clippy --offline --workspace --all-targets --all-features -- -D warnings` `rc=0`；`cargo build --offline --workspace --all-targets` `rc=0`；`cargo test --offline --workspace --jobs 3` **100 passed / 0 failed / 0 ignored**（29 个测试结果行；含 `b4_s1_plan_cancel_dispatch_preconditions_and_illegal_action`、`b4_s1_plan_usage_adjust_period_and_scope`、`b4_s1_bank_import_claim_allocate_reverse_and_file_guard` 三项 B4-S1 集成测试）。
- **Node 门禁**（`logs/ntypecheck.log`、`logs/ntest.log`、`logs/nbuild.log`）：`pnpm install --frozen-lockfile` 成功；`pnpm -r --if-present typecheck` `rc=0`；`pnpm -r --if-present test`：admin-web **38 文件 / 292 项通过**（覆盖率 99.62/92.59/99.64/99.62）、web **20 文件 / 188 项通过**；`pnpm -r --if-present build` `rc=0`。
- **被测树边界**：`git diff origin/b4/backend HEAD -- apps/api crates migrations scripts/db apps/worker docs/TECH.md` 为空；本轮未改任何实现/测试/迁移/前端代码，只改 `docs/QUALITY.md`、`docs/PROGRESS.md`。

### 22.3 重点 1：计划取消三项修复（`C2`–`C9`、`U10`、`U16`–`U20`）

- **权限与协议**：普通财务 `cashier` 调 `sm0602-1-a02` → **403 `FORBIDDEN`**，计划仍 `waiting`、`row_version` 不变；缺 `If-Match` → **428 `VERSION_REQUIRED`**；过期 `If-Match` 在取消/入账/认领/核销/反核销/调整/账户启停/期间关账均 **412 `STALE_VERSION`**；`reason` 缺失 422。
- **无已生效变更守卫**：合同仅 v1 生效时取消 → **409 `06_024_GUARD`**；新增 v2 仅 `locked` 时仍 **409 `06_024_GUARD`**（未把 locked 误算生效）；v1 置 `replaced`、v2 置 `active` 且 `active_revision=2` 后取消 → **200**：`status=cancelled`、`action_code=sm0602-1-a02`、`row_version=1→2`、`history_id` 精确等于 `sys_audit.id`，审计 `changes.after={status:cancelled,action_code,reason}`，`fin_receivable` 该计划 **0** 行；已取消再取消/再入账 → 422 `06_024_STATE`/`06_023_STATE`。
- **booked 终态**：真实入账生成应收后 `booked` 再取消 → **422 `06_024_STATE`**；响应无 `ar_id` 字段但 DB `fin_receivable` 唯一（1 行、金额/到期日正确）。
- **真实 UI**：`cashier` 在 UI-06-01 对 `waiting` 计划无「取消」按钮（仅有其权限内的入账）；`lead` 可见；通过 UI 取消无变更计划收到 409 且对话框展示 `06_024_GUARD`；SQL 夹具推进 V3 生效后再次 UI 取消 200 并刷新为「已取消」，DB `cancelled/row_version=2`、审计 1、无应收。

### 22.4 重点 2：客户预收（`contract_id=NULL`）跨合同核销强制审批（`G3`–`G18`、`H6b`/`H6c`、`K2`）

- 认领 `CL_ADV` 600.00 以 `contract_id=NULL` 创建、幂等重放同 `claim_id` 且无重复；自审被拒 **409 `06_028_GUARD`**；主管核实 200 返回 `approved`、`action_code=sm0612-1-a01`、`row_version=2`、`history_id=sys_audit.id`，审计 `after.conclusion` 留痕，重放不增版本；缺/空 `conclusion` 422 `INVALID_FIELD`。
- 预收认领核销客户应收：缺省 `approval_id` → **422 `06_008_APPROVAL`**；无效审批（动作 `reverse`、对象为另一认领、`source_version` 过期、`applicant_id` 非当前操作人、资源 `fin_adjustment`）**全部 422 `06_008_APPROVAL`**，且 `fin_allocation=0`、5 张无效审批均未消费；明细合计≠总额 422 `INVALID_FIELD` 且审批未消费。
- 有效审批（`resource=fin_allocation`、`action=cross_contract`、`object_id=claim`、`source_version=claim.row_version`、申请人=操作人、复核人=财务主管）核销 600.00 → **200**、`remaining=0.00`；同幂等键重放返回同 `allocation_ids=[ALLOC1]`、`fin_allocation` 仍 1 行；`wf_instance.consumed_at` 非空且 `consumed_by=操作人账号`；认领 `allocated=600.00/frozen=0.00`；应收 AR1 `allocated=600.00/outstanding=400.00/status=partial`；`fin_allocation_line` 合计 600.00 且 1 行、`fin_ar_line.allocated` 同步 600.00；核销单保留 `approval_id/operator_id/reviewer_id`，`fin_refund` 相关认领 **0** 行。
- 审批一次性：认领已核销完后再次核销 → **422 `06_008_AR_EXCESS`**；反核销恢复可用余额后用已消费审批再次核销 → **422 `06_008_APPROVAL`**，正向核销仍 1 行（另 1 行为负向冲回）。
- 对照与边界：非空合同同合同核销免审批 200；非空合同跨合同应收缺审批 422 `06_008_APPROVAL`、凭有效审批 200；跨客户认领抵他客户应收 → **409 `06_008_SCOPE_MIXED`** 且应收/认领金额均未变（整批回滚）。

### 22.5 重点 3：S1 六页实际权限/掩码/412/幂等/分页/反核销勾稽

- **独立 API 探针 151/151 通过**（`probes/api-probe-results.json`）：覆盖期间/关账/重叠、收款账户初始化与启停、收款登记幂等与交易号防重、认领与核实、核销与反核销、调整延期、催收、分页/筛选、权限与跨主体隔离、并发防超占；关键明细见 22.2–22.4 与下表。
- **真浏览器 UI 27/27 通过**（`probes/ui-results.json`）：`cashier` 真实加载 UI-06-01～06 六页均含财务管理页且无范围外可交互入口，除前端主动降级的 `org-employee`/`crm-customer`/`sys-entity` lookup 403 外**无财务端点 4xx/5xx**；`sales_a` UI-06-02 筛选 `partial` 后仅见本人客户 AR1（AR1 号 `AR-20261226-8D1F124B` 或当轮值），不见客户乙 AR3；直访 UI-06-03 被拦截到 `/403` 且零账户表；`auditor` 六页只读（无入账/取消/启停按钮、账户仍掩码）；`lead` 可见关账与启停按钮；UI-06-03 账户列表仅末 4 位（`•••• 1222`/`•••• 2109`/`•••• 6789`），完整账号不出现在 DOM；`TBD-79` 新建资金账户对话框提示、提交按钮禁用且写请求 0；收款资料关联页签展示真实 064 行与 `profile_id`；UI-06-06 台账展示正向核销 600 与反核销负向行 -200。
- **权限/数据范围/隔离**：`sales_a` 仅见客户 A 应收/计划/收款，`sales_b` 仅见客户 B；销售乙读客户甲应收详情 404；审计可读本主体全部正向/负向核销；主体 1 的主管/审计/出纳对主体 2 的应收/核销/账户列表不可见、详情 404 隐藏、取消主体 2 计划 403/404 且状态未变；销售发起核销 403；猜测 `POST /staff/definitions/fin-bank-account` 返回 404/405 且零建档。
- **字段掩码**：`fin_bank_account` 详情/列表默认 `account_ref=********6789`；临时增加显式 `field_modes={"fields":["account_ref"],"modes":["full"]}` allow 规则后主管可见完整账号，普通财务仍掩码；测试后已删除临时规则。审计/日志不泄露完整账号（探针响应与 UI DOM 均校验无明文）。
- **游标分页与筛选**：60 条合成应收 + 原有 4 条共 64 条，`limit=20` 4 页（20/20/20/4）无重无漏；非法游标 400 `06_044_CURSOR`；`limit=0`、非法 `status`、非白名单筛选键均 422 `06_044_FILTER`；`status=partial` 精确命中 AR1。
- **反核销与冲正勾稽**：反核销缺 If-Match 428/旧 412/无效审批 422 `06_009_APPROVAL`/超额 422 `06_009_REVERSAL_EXCESS`；有效 200 返回 `reversal_id`、`signed_amount=-200.00`，重放同 `reversal_id` 且仅 1 条负向行；负向核销行 `amount=-200.00 original_id=ALLOC1`，原单 `amount=600.00` 未被删改；负向分摊行合计 -200.00；认领 600→400、应收 AR1 allocated 900→700/outstanding 100→300、`fin_ar_line` 900→700；审批消费、审计 `fin_allocation.create/reverse`、`fin_claim.allocate` 各 1；复用审批 422 `06_009_APPROVAL`、累计超额 422 `06_009_REVERSAL_EXCESS`；全库勾稽 SQL（应收 allocated=Σ核销、outstanding=original+adjustment-allocated、认领 allocated=Σ核销、核销单 amount=Σ明细）**不一致数 0/0/0**，`fin_refund` 无记录。
- **其他 S1 行为**：停用账户收款 422 `06_006_ACCOUNT`、关账期间收款 422 `06_006_PERIOD_LOCKED`、远未来到账 422、交易号重复 409 `06_006_TRADE_DUP`、认领超额 422、并发两笔 600 认领恰好一成一拒（200 + 422 `06_007_CLAIM_EXCESS`，DB 仅 1 行 600.00）、调整延期凭审批 200 更新 `due_on=2027-01-15`（无效动作审批 422 `06_003_EVIDENCE` 符合 PRODUCT §11.4 约定）、催收越权 403/本人 200 且不改应收状态金额。

### 22.6 重点 4：迁移 `20261226000100_b4_finance.sql` 与初始化脚本

- **两次幂等**：全新 `hope` 库执行 `hope-migrate migrate` 后 `_sqlx_migrations=16`，第二次执行 `rc=0` 且迁移记录/表数不变；结果 `tables=168`、`fin_*` 表 **25**、`iam_rule(fin_*)=185`、`fin_*` 通配规则 **0**、本批新增 `sys_file/sys_upload` 规则 **24**（3 角色 ×2 资源 ×4 动作）。
- **账号分离**：`hope-migrate check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`（`account separation ok`）；运行账号执行 `CREATE TABLE qa_ddl_probe` 实测 `ERROR: permission denied for schema public`；`hope-api` 仅注入运行账号 `DATABASE_URL` 启动。
- **回退与重建**：执行 `scripts/db/b4_finance_rollback.sql` 后：`tables=143`、`fin_*` 表 0、`fin_*` 规则 0、`sys_file/sys_upload` 三角色规则 0、`iam_rule` 总 923→714、`_sqlx_migrations=15`、`finance_lead` 角色 0；排除本批规则后的既有规则 md5 前后一致（`89693ac3685d141bb7c9f128f3cd451d`）；再 `migrate` 完整恢复 168/25/185/24/16/923 且 `check-separation` 再次通过。
- **初始化脚本与 B4M6-13**：`scripts/db/b4_bank_account_init.sql` 普通建档成功且写 `fin_bank_account.init` 成功审计；重复编码被拒仅 1 行；同 `(account_ref, currency)` 异 `code` 被拒且写 `result=deny` 审计；带 `profile_id` 执行后 `fin_account_profile` 落库 1 行，`064` 列表与 `089` 详情经真实 API 可读（不存在 UUID 详情 404 非 500）；API 详情默认掩码 `********1222`；`POST /staff/definitions/fin-bank-account` 404/405 且零建档。

### 22.7 重点 5：决策编号与待决策项

- 全仓 `docs/`、`scripts/`、`migrations/` 检索：`D-015` **0** 处（旧号已清理）；`docs/PROJECT.md` 决策表 16 行（`D-001`～`D-014`、`D-018`、`D-019`）无重复 ID；`D-018`/`D-019` 各 1 条定义行，引用处（PROGRESS/NB-1/TECH/PRODUCT）未产生新定义；全仓定义无重号。
- `TBD-77`～`TBD-92` 逐项在 `docs/PRODUCT.md`/`docs/TECH.md` 有登记（出现计数 7～21）；`B4-P0-1`～`B4-P0-4`（含 P0 卡 A 口径）均有据可查（计数 4～12）；`docs/PROJECT.md` B4 决策入口与 `docs/PRODUCT.md` §11.9 一致。

### 22.8 重点 6：前端不伪造与范围边界

- 静态：`apps/admin-web/src/views/finance`、`components/finance`、`layouts/AdminLayout.vue` 中无可交互的退款/开票/发票/对账/结算单/导出/回签/线下签署入口；`financeCatalog.ts` 仅注册 S1 六页；API 层无 `refund/invoice/statement/export` 调用；后端 `routes.rs` 仅挂载 S1 15 组接口，未挂载 API-06-010～020 及 031～039 等 S2/S3 路由。
- 运行时：真浏览器对六页扫描可见 button/a/tab/menu 无范围外文案；六页全部网络请求无范围外端点；财务菜单 6 项（收款计划与用量、应收及催收、账期与资金账户、到账与银行流水导入、款项认领、核销分配与冲正）；受控下载/标准模板仅走真实文件或本地模板逻辑，未伪造业务导出。

### 22.9 B4M6 S1 相关场景覆盖映射与证据边界

- **独立黑盒/真 UI 直接实测**：B4M6-06（booked 取消 422、终态）、10（期间边界/关账/主体隔离）、12（调整审批与先反核销/代码，`06_003_EVIDENCE`）、13（初始化脚本/064/089/TBD-79/猜测路由）、14（账户启停与停用禁新流水）、16（交易号防重/期间/未来时间）、19（认领与回款口径）、20（并发超占/越权）、21（自审/`conclusion`/员工外键审计）、23（跨合同审批/同合同免批/一次性/`request_key` 重放）、24（defer 延期不改原到期）、26（混客户/超额/头行金额恒等）、30（反核销负向行/派生/不记退款）、43（游标/筛选错误码/分页/详情越权）、54（幂等回放优先旧 If-Match、`KEY_CONFLICT`）、55（`history_id=sys_audit.id`、无 `sys_state_history`）、56（跨主体硬隔离）、57（部分角色矩阵直接实测，其余见下）、58/53/59（文件守卫/首款/按量精度由已执行 Rust 集成测试覆盖，见下）。
- **已执行测试套件覆盖（非仅 03/04 自述，本轮实际运行通过）**：`cargo test --workspace` 100/100 含 `b4_s1_plan_cancel_dispatch_preconditions_and_illegal_action`、`b4_s1_plan_usage_adjust_period_and_scope`、`b4_s1_bank_import_claim_allocate_reverse_and_file_guard` 与 `it_03_06_first_payment_gate_and_b4_fixture`（B4M6-53 首款读取 `fin_claim`）；admin-web 292 项单测含 financeRules/字段掩码/权限目录/审批消费逻辑。**证据边界**：02/03/04/05/07/08/09/11/15/17/18/22/25/53/58/59 中的导入预检 CSV、用量凭据、`SM0611/SM0615/SM0617/SM0621` 全尾码、文件下载守卫、多应收拆单尾差与 Worker 自动入账，本轮未逐条重复独立黑盒（由上述已执行集成/单测覆盖）；未发现相反证据，但结论不把它们表述为本轮独立探针逐项实测。

### 22.10 非阻断观察、未测项与状态

- **OBS-22-01（非阻断，lookup 降级噪声）**：财务角色打开六页时前端会请求 `org-employee`/`crm-customer`/`sys-entity` 联想接口并收到 403，页面按已登记策略回退为 ID 前缀并提示，不影响业务数据与权限隔离；浏览器控制台会有资源 403 噪声，属既有 `B4-S1-NB-3` 已登记适配，不是本轮阻断。
- **OBS-22-02（非阻断，数值显示）**：列表金额按契约原值返回，`3000.00` 可能显示为 `3000`（`B4-S1-NB-2` 已登记），前端按 BigInt 分计算；本轮探针按数值语义断言，未发现精度丢失。
- **OBS-22-03（非阻断，隐藏策略）**：无权/跨主体详情返回 404 隐藏、越权动作 403，与既有安全策略一致，不泄露他方对象存在性。
- **未测项**：性能压测未做（按指令）；未做生产部署/高可用/备份恢复演练；`hope-worker` 进程未独立启动做真实轮询（Worker 自动入账/周期触发由 Rust 集成测试覆盖）；未对 89 个 API 逐一负向穷举；审批单以 SQL 合成夹具置入 `wf_instance`（审批流转本身属 B1/B3 已验收范围），核销/反核销的关键审批绑定、消费、复用与账务均经真实 API 验证。
- **状态**：按指令将 `docs/PROGRESS.md` B4-S1 后端与前端两行由「待验收」转「已验收」（验收人 05，验收日期 2026-12-26，依据本节 §22），同步关闭 `B4-S1-FE-B01`，批次「财务与激励」仍为「进行中」（S2/S3 未开始）；未合并 main、未打 tag、未部署。证据归档 `/home/trae/b4-s1-reverify-evidence/`。

## 23 B4 S2 模块 06 退款与开票前后端独立验收（通过：0 阻断，可转「已验收」）

> 验收日期：2026-12-26（北京时间）
> 验收人：05 独立质量与安全（只读审查，未修改被测实现；仅追加本节 `docs/QUALITY.md`，并按指令更新 `docs/PROGRESS.md` B4-S2 状态行）
> 被测树：`origin/b4/frontend-s2` HEAD `25d64fb79cfc670e3ead670cbf480cf03d940926`（含 `origin/b4/backend-s2` `750819c` 与合并提交 `18d8032`；独立核对 `git diff 750819c..25d64fb -- apps/api crates migrations scripts/db apps/worker` **0 行差异**；前端实现 `327d44d`，证据提交 `25d64fb`）；分支 `b4/frontend-s2`，未合并 main、未打 tag、未部署
> 验收依据：`docs/PRODUCT.md` §11（含 UI-06-07/08/11、API-06-010/011/012/013/020/031～034、B4M6 场景）、`docs/TECH.md` §19（含 §19.9 D-023 门户合同补齐）、`docs/PROJECT.md` D-020～D-023、`docs/QUALITY.md` §22
> 独立证据归档：`/home/trae/b4-s2-reverify-evidence/`（`probes/probe.py`、`probes/setup.py`、`probes/reset.sh`、`probes/cdp-check.mjs`、`probes/probe-results.json`、`logs/*.log`、`logs/cdp-ca-admin.json`、`logs/cdp-ca-seed.json`）

### 23.1 结论

**通过。B4-S2 退款、开票、客户中心发票页、门户合同补齐（0017）与迁移/决策/范围边界 5 项重点全部独立实测通过，无阻断项，B4-S2 前后端可转「已验收」。** 本轮未复用 03/04 自述或 E2E 结果作为结论：以全新隔离 PostgreSQL 18.7 集群 + 真实编译 `hope-api`（仅运行账号 `DATABASE_URL`）+ 真实 `hope-migrate` 建立独立黑盒探针 **53/53** 断言（业务写操作全部走真实 HTTP，含 Cookie+CSRF、`If-Match`、`Idempotency-Key`；仅账号/客户/合同/披露/认领/期间/文件/审批单等前置夹具用 SQL 构造并在探针源码披露）；另以真实 Nuxt SSR/BFF 与 Chrome CDP 实测页面 302/200 头、SSR 不泄露票据数据、运行时零 `/staff/` 调用与窄披露表现。

| 重点复验项 | 结果 | 独立实测摘要 |
|---|---|---|
| 1 退款 | **通过** | `unknown` 同 `attempt` 异幂等键返回同 `payment_id` 且 `fin_refund_payment` 仅 1 行、核实待办 1 条；异 `attempt` **409 `06_011_PAYMENT_BUSY`**；终态再付款 **409 `06_011_PAYMENT_BUSY`** 且认领 `frozen/refunded` 不重复变化；缺 `paid_at`/`proof_id`/`period_id` 均 **422 `06_011_PAYMENT_PROOF`**；自审 **409 `06_027_GUARD`** 且审批 `consumed_at IS NULL`；正常审批 200 `ready` 且审批一次性消费、重放 **422**；取消退款（a07）**200 `cancelled`** 且认领 `frozen=0.00` |
| 2 开票 | **通过** | 额度超限 **409 `06_012_INVOICE_LIMIT`**；价税合计不符 **409 `06_013_TAX_SUM`**；部分红冲 200 原票 `partial`、累计超额 **422 `06_013_RED_EXCESS`**、全额红冲 200 原票 `reversed`；作废首张红票恢复原票 `partial`、作废剩余红票恢复 `valid`；未开齐确认 **409 `06_032_GUARD`**；驳回（a04）/撤销（a05）均 200 且 `reserved=0.00`；已有非 void 票取消 ready **409 `06_034_GUARD`**；交付 200 `delivered` 且两张非作废票 `delivered_at` 均写入；登记幂等重放不重复释放占用 |
| 3 客户中心发票页 | **通过** | 门户列表每卡严格 6 字段（`binding_id,file_id,gross,id,invoice_no,status`）且无 `net/tax`；API/BFF/SSR 均 `Cache-Control: no-store`、`Pragma: no-cache`、`X-Robots-Tag: noindex, nofollow, noarchive`；未登录 SSR **302** 跳转 `/portal/login?return_path=/portal/invoices`；跨客户合同 **422 `06_020_BUYER`**（错误响应仍 no-store）；普通成员申请 **403** 且 `fin_bill_request` 行数不变；窄披露（scope `["body"]`）仅 `revision/title`，无 `entity_id/lines/amount`，窄披露账号页面不显示金额且无票据；CDP 实测网络仅 `/api/portal/session|invoices|contracts`，**零 `/staff/` 调用** |
| 4 门户合同补齐（0017） | **通过** | 无绑定种子客户成员合同详情 **200** 含 `entity_id/lines`；已撤销/过期绑定成员仍 **403** 且不被回填；窄披露仅 `revision/title`；宽披露（`amount+body`）返回 `entity_id/lines`；`field_modes` `hidden` 移除 `entity_id`、`masked` 输出 `entity_id=0***1`/`lines.amount=***`；0017 回退仅删除回填的有效绑定、保留 revoked 行并移除 `_sqlx_migrations 00300`，重放恢复 |
| 5 迁移/决策/范围外 | **通过** | 0015～0017 全新库连续两次 `migrate` 幂等（18 迁移/25 `fin_*` 表/S2 6 资源规则 60 条）；`check-separation`：`migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`；0017→0016→0015 回退后 15 迁移/0 `fin_*` 表/0 `fin_*` 规则，重放恢复 18/25/60 且 `ct_contract` 基线规则 3 条；`D-020～D-023` 在 `docs/PROJECT.md` 各 1 条定义无重号；S2 两页与门户页静态/运行时均无对账账单、导出、附件、线下回签、员工代客开票假入口 |

### 23.2 独立环境与门禁实测

- **环境**：全新隔离 PostgreSQL 18.7 集群（`initdb` 新建于 `/tmp/qa-b4-s2/pgdata`，`127.0.0.1:55489`；`hope_migrator` 迁移账号 + `hope_runtime` 运行账号）；Rust stable `1.100.1`（`RUSTUP_TOOLCHAIN=stable`，`CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/home/trae/cc`）；Node `v24.24.0` / pnpm `10.12.4`；真实编译 `hope-migrate`/`hope-api`（`127.0.0.1:18489`，仅注入运行账号 `DATABASE_URL`）；真实 Nuxt 4 开发 SSR/BFF（`127.0.0.1:13000`，`NUXT_API_BASE_URL=http://127.0.0.1:18489`）；Chrome 157 CDP（既有桌面浏览器新建临时标签，完成后关闭）。
- **文档与基线门禁**：`python3 scripts/ci/check_docs.py` 通过；`docs/requirements` `sha256sum -c SHA256SUMS.txt` 全部 OK（详见本轮修改后复跑记录）。
- **Rust 门禁**（`logs/cargo-build.log`、`logs/clippy.log`、`logs/cargo-test.log`）：`cargo fmt --all -- --check` 通过；`cargo clippy --offline --workspace --all-targets --all-features -- -D warnings` `rc=0`；`cargo build --offline --workspace --all-targets` `rc=0`；`cargo test --offline --workspace --jobs 3` **103 passed / 0 failed / 0 ignored**（含 `b4_s2_refund_payment_guards_idem_and_scope`、`b4_s2_invoice_red_restore_portal_and_limits`、`b4_s2_portal_contract_invoice_fields_and_seed_member` 三项 B4-S2 集成测试）。
- **Node 门禁**（Node 24，`logs/pnpm-*.log`）：`pnpm install --frozen-lockfile` 成功；`pnpm -r typecheck` `rc=0`；`pnpm -r test`：web **22 文件 / 222 项通过**、admin-web **40 文件 / 322 项通过**；`pnpm -r build` `rc=0`。
- **被测树边界**：`git diff 750819c..25d64fb -- apps/api crates migrations scripts/db apps/worker` 为空；本轮未改任何实现/测试/迁移/前端代码，只改 `docs/QUALITY.md`、`docs/PROGRESS.md`。

### 23.3 重点 1：退款（API-06-010/011/031、SM0615-1/SM0616-1）

- **冻结与幂等**：销售 `sa` 对已核实认领 10000.00 申请退款 200 返回 `frozen=10000.00`；同幂等键重放返回同 `refund_id`；同键改 `reason` **409 `KEY_CONFLICT`**。第二笔 5000.00 退款用于取消解冻勾稽。
- **审批守卫与一次性**：缺 `If-Match` **428 `VERSION_REQUIRED`**；缺审批 **422 `06_031_EVIDENCE`**；自审（`decided_by` 为申请人）**409 `06_027_GUARD`** 且审批 `consumed_at IS NULL`；有效审批 200 `ready/row_version=2` 且 `consumed_at IS NOT NULL`；同审批再批 **422 `06_031_STATE`**。
- **unknown 防重付**：`attempt=1 result=unknown` 200 返回 `payment_id`、`status=unknown`，`desk_todo(refund_payment_check,open)=1`；同 `attempt` 异幂等键 200 返回同 `payment_id`，`fin_refund_payment` 仅 1 行；异 `attempt=2` **409 `06_011_PAYMENT_BUSY`**；待办不重复。
- **成功四要素与闭环**：缺 `proof_id`/`paid_at`/`period_id` 三组均 **422 `06_011_PAYMENT_PROOF`**；有效 `attempt=1 result=success` 200 复用原 `payment_id`，认领 `frozen=0.00/refunded=10000.00`；同幂等键重放（旧 `If-Match`）200 原结果；终态新 `attempt=2` **409 `06_011_PAYMENT_BUSY`** 且 `frozen/refunded` 不再变化。
- **取消解冻勾稽**：第二笔退款审批 `ready` 后执行 `sm0615-1-a07`（原审批依据）200 返回 `cancelled/row_version=3`，认领 `frozen=0.00`，`fin_refund.status=cancelled`。

### 23.4 重点 2：开票（API-06-012/013/032/033/034、SM0617-1/SM0619-1）

- **申请与额度**：客户管理员对 K_INV 申请 20000.00 200 返回 `reserved=20000.00`；同幂等键重放同 `request_id`；申请 20000.01 **409 `06_012_INVOICE_LIMIT`**；普通成员 `ca_plain` 申请 **403** 且 `fin_bill_request` 计数 1→1（零落库）。
- **审批与登记**：a01 批准 200 `ready` 且审批一次性消费；`net=10000.00,tax=1300.00,gross=12000.00` **409 `06_013_TAX_SUM`**；有效首张正票 12000.00（`10619.47+1380.53`）200，预留 20000→8000；同幂等键重放返回同 `invoice_id` 且预留仍 8000；第二张正票 8000.00 200 预留 0.00。
- **开齐守卫与红冲恢复**：仅登记 12000.00 时确认开齐 **409 `06_032_GUARD`**；两张正票后确认开齐 200 `issued/row_version=3`。部分红冲 5000.00 200 原票 `partial`；累计超额 15000.00 **422 `06_013_RED_EXCESS`**；补足红冲 7000.00 200 原票 `reversed`；作废首张红票 200 `void` 原票恢复 `partial`；作废剩余红票 200 原票恢复 `valid`（票面金额不改）。
- **交付、驳回与撤销**：交付 a03 200 `delivered/row_version=4`，两张非作废票 `delivered_at IS NOT NULL`；新申请 4000.00 由 a04 驳回 200 `rejected` 且 `reserved=0.00`；新申请 3000.00 由 a05 撤销 200 `cancelled` 且 `reserved=0.00`；新申请 2000.00 批准并登记正票后 a06 取消 **409 `06_034_GUARD`**。

### 23.5 重点 3：客户中心发票页（UI-06-11、API-06-020、BFF）

- **严格 6 字段与隔离**：`GET /api/v1/portal/invoices` 200 返回 2 张票，逐卡键集合精确为 `binding_id,file_id,gross,id,invoice_no,status`，无 `net/tax`；`ca_admin` 查 K_B **422 `06_020_BUYER`**，`cb_admin` 查 K_INV **422 `06_020_BUYER`**，错误响应 `Cache-Control` 仍含 `no-store`；未登录 API **401**；员工令牌访问门户 **403**。
- **头与未登录跳转**：API 列表 `Cache-Control: no-store`、`Pragma: no-cache`；BFF `GET /api/portal/invoices` 200 同含 `no-store`、`no-cache`、`X-Robots-Tag: noindex, nofollow, noarchive`（未登录 BFF 401）；SSR 未登录 `GET /portal/invoices` **302** `Location: /portal/login?return_path=/portal/invoices` 且带 no-store/no-cache/noindex；登录后 SSR 200 同头且 HTML **不含**任何票据号/金额（`QA-INV-1`、`12000.00`、`QA-INV-2`、`8000.00` 命中 0）。
- **普通成员与窄披露**：普通成员申请 **403** 且不落库；`ca_seed` 窄披露合同仅 `revision/title`，页面合同筛选不显示金额、票据 0 张、提示无发票权限；`ca_admin` 页面正常渲染 2 张票据。CDP 运行时请求仅 `/api/portal/session`、`/api/portal/invoices?limit=10`、`/api/portal/contracts?limit=100`，`staffCalls=[]`；页面源码与 BFF 工具静态检索无 `/staff/` 调用。

### 23.6 重点 4：门户合同补齐（0017、D-023、API-03-008/009）

- **种子成员与撤权安全**：无 0009 绑定的生效种子成员 `ca_seed` 读取 K_REF **200**，含 `entity_id` 与 `lines`；已撤销绑定 `ca_revoked`、过期绑定 `ca_expired` 读取 K_REF 均 **403 `FORBIDDEN`**（基线兜底未触发，未绕过撤权）。
- **字段收敛与披露**：窄披露 `["body"]` 返回键仅 `revision,title`（无 `entity_id/lines/amount`）；宽披露 `["amount","body"]` 返回 `entity_id=E1` 与 `lines`（白名单字段）。
- **field_modes**：成员级 `ct_contract.read` 规则 `field_modes` 置 `hidden entity_id` 后响应移除 `entity_id` 且保留 `lines`；置 `masked entity_id,lines.amount` 后返回 `entity_id=0***1`、`lines[0].amount=***`（其他字段按规则保留）。
- **0017 迁移回填与回退**：独立 `qa_mig` 库模拟「种子成员（无绑定）」与「revoked 成员（已撤销 0009 绑定）」，0017 两次执行后种子成员新增 1 条有效绑定、revoked 成员保持 0 有效/1 撤销；执行 `b4_s2_portal_contract_grant_rollback.sql` 后仅删除回填的有效绑定、revoked 行保留，`_sqlx_migrations` 00300 记录移除；重放恢复。

### 23.7 重点 5：迁移 0015～0017、决策唯一与范围外边界

- **两次幂等与账号分离**：全新 `qa_b4` 连续两次 `hope-migrate migrate` 均 `rc=0`，`_sqlx_migrations=18`（最大 `20261226000300`），`fin_*` 表 25 张，S2 6 资源 `iam_rule=60`，`customer_member(0009)` 的 `ct_contract` 规则 3 条；`check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`。
- **回退重放（全链）**：独立 `qa_chain` 库升级两次后依次执行 0017/0016/0015 回退脚本：迁移 18→15、`fin_*` 表 25→0、`fin_*` 规则 233→0；再 `migrate` 两次恢复 18 迁移/25 表/S2 规则 60 且 `check-separation` 仍通过。`qa_mig` 另验证 0017 回退保留 revoked（见 23.6）。
- **决策唯一**：全仓检索 `D-020～D-023`，`docs/PROJECT.md` 决策表各 1 条定义行（无重复 ID/重复定义），其余出现均为 `PROGRESS.md`/`TECH.md`/`PRODUCT.md`/迁移与源码引用，不产生新定义。
- **范围外无假入口**：静态扫描 `FinanceRefundsView.vue`、`FinanceInvoicesView.vue`、`components/finance/s2/*`、`financeS2Catalog.ts`、门户发票页：仅说明性文字提及不提供导出/附件/线下回签/代客开票，无可交互按钮/链接/路由；`MODULE6_S2_PAGES` 仅 UI-06-07/08 两页，财务菜单无对账/账单页；门户页仅 `/portal`、`/portal/login` 普通链接与 BFF 发票/合同接口。

### 23.8 非阻断观察、未测项与状态

- **OBS-23-01（非阻断，前端 PROGRESS 行缺失已补）**：被测树原 `docs/PROGRESS.md` 仅登记 B4-S2 后端与契约一行，04 前端交付未单列行；按本轮验收指令补登前端行并将两行转「已验收」。
- **OBS-23-02（非阻断，UI 路由 meta 冗余）**：`apps/admin-web/src/router/financeS2Routes.ts` 对 UI-06-07/08 同时写入 `permission` 与 `anyPermissions`，与 PRODUCT §11.3.1「只写其一」提示存在冗余；因 `anyPermissions` 包含同一 `permission`，对具备 054/056 的角色行为与仅写 `permission` 一致，未造成越权或功能阻断（建议后续清理）。
- **OBS-23-03（非阻断，窄披露合同编号可见）**：仅 `body` 披露的合同在门户合同筛选中仍显示 `contract_no`（无 `amount/entity_id/lines`），符合窄披露边界，不构成金额/主体/标的泄露。
- **未测项**：性能压测未做（按指令）；未做生产部署/高可用/备份恢复演练；`hope-worker` 未独立启动做真实轮询（S2 无新增 Worker 任务）；审批流本身以 SQL 合成 `wf_instance` 夹具置入（审批流转属既有 B1/B3 已验收范围），S2 审批绑定/自审/一次性消费/复用均经真实 API 验证；未对 S2 全部 6 资源 054～059/079～084 列表/详情逐角色穷举（由已执行 Rust 集成测试与列表/详情探针覆盖关键范围与脱敏）；未对 012 全部字段错误组合逐一穷举。
- **状态**：按指令将 `docs/PROGRESS.md` B4-S2 后端与前端两行转「已验收」（验收人 05，验收日期 2026-12-26，依据本节 §23），批次「财务与激励」仍为「进行中」（S3 对账与账单中心未开始）；未合并 main、未打 tag、未部署。证据归档 `/home/trae/b4-s2-reverify-evidence/`。


## 24 B4 S3 模块 06 对账与账单中心前后端独立验收（通过：0 阻断，可转「已验收」）

- **验收对象**：`b4/frontend-s3` 提交 `1ea2f86`（含 `b4/backend-s3` 提交 `9a7630d`，即 D-025 联调契约补齐）。依据 `docs/PRODUCT.md` §11.11（D-024/D-025）、`docs/TECH.md` §20、13 份 V1.0 正式需求（`SHA256SUMS` 13/13 通过）。验收方式：独立环境真实 PostgreSQL 18 + 真实 `hope-api` + 真实 Nuxt 4 生产 SSR/BFF + 独立黑盒探针与静态核对；未修改被测实现，未合并 main、未打 tag、未部署。
- **验收人/日期**：05 独立质量与安全，2026-12-26（北京时间）。

### 24.1 结论

**通过，0 阻断，B4-S3 后端与前端两行可转「已验收」。** 五项重点均以独立实测证据通过：

1. **替代无双空窗**：037 先校验状态边（如 published 用 a06 -> 422 `06_037_STATE`），再强制要求存在指向旧版、状态为 published/disputed/confirmed 且具备 `publish` 凭据的新版；新版草稿或手工伪置 published（无 publish 凭据）均 409 `06_037_GUARD`，旧版保持原状态/版本；已完成 `replaced_confirmed=true/false` 两条路径。
2. **确认顺序**：可见性 -> 旧版/更高版本与 body.revision -> `If-Match` -> 未决异议 -> 状态错，已逐顺位构造反例验证（跨客户 422 `06_016_STATEMENT_HIDDEN` 优先于过期 If-Match；旧版/错 revision 409 `06_018_OLD_REVISION` 优先于过期 If-Match；未决异议 409 `06_018_DISPUTE_OPEN` 优先于状态 422；缺 If-Match 428、过期 412；最终 state -> 422 `06_018_STATE`）。`details` 严格 6 键且只回本链可见最新版本（同客户同主体另一链 rev3 存在时，A1 旧版仍精确指 A1-V2 rev2，不串 A2-V3）。
3. **门户多链与隔离**：同客户同主体 A1/A2 两条链并存（A1 rev1-2、A2 rev1-3），015 严格 8 字段并按 `chain_key` 分组、016 严格 12 字段且 lines 严格 5 字段；`no-store`/`noindex` 在 API、BFF、SSR（302 与 200）均生效；未登录 302 带 return_path、员工 Cookie 302；已登录 SSR HTML 仅加载壳，无单号/金额/已渲染卡片/来源单号/异议文案；跨客户 016/018 均 422 `06_016_STATEMENT_HIDDEN` 且无 `details`、无金额/单号泄露；普通成员（仅 list/read）确认 403 且版本号/状态/动作凭据均未变。
4. **异议与 087**：017 累计 5000+25000=30000.00 允许、再 0.01 拒 422 `06_017_DISPUTE_EXCESS` 未落库；disputed 上追加异议自环不改父版本；017 不改账单金额/余额口径；038/039 全程不改父账单 `row_version`/`status`，写 `decision`/`resolved_at`/待办完成；087 对 finance/finance_lead/auditor 全文、无 field_modes 缺省与显式 masked 为「首字符+`***`」且不等于原文、hidden 省略键；`fin_ops` 调 `sys-audit` 为 403 但 087 详情 200 全文；跨主体财务（E2）与无权限销售均 404 `06_087_HIDDEN`，不泄露原文或掩码。
5. **迁移、范围外与决策**：迁移 `20261226000400`（0018）与 `20261226000500`（00500）两次 `migrate` 幂等（20 条不重复）；00500 回退删列/索引/字段模式/迁移记录，0018 回退仅清 0007/0010 的 S3 规则并保留 auditor 8 条与业务数据；重放后规则恢复、`chain_key` 按链根回填（A 链 3 版归 A1、B 链 2 版纠正错误值归 B1）、NOT NULL 与 `ix_fin_statement_chain_key` 存在；`check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`，运行账号真实 DDL/ALTER 被拒而 DML 可用。范围外无假入口，`API-06-019` GET/POST 均 404，无 `fin_statement_binding` 表/列；`D-024`/`D-025` 各 1 条定义行、22 条决策无重号。

### 24.2 独立环境与门禁实测

- **环境**：Rust stable `rustc 1.100.1 (20ddd0171 2026-11-25)` / cargo 1.100.1；Node `v24.24.0`、pnpm `10.12.4`；PostgreSQL 18（`/home/trae/pg/usr/lib/postgresql/18/bin`，本机新建隔离集群 `127.0.0.1:55493`，独立角色 `hope_migrator` / `hope_runtime`，库 `qa_b4s3` 用于业务探针、`qa_mig` 用于迁移回滚/回填/账号分离）。
- **服务**：当前树编译的 `hope-api`（`127.0.0.1:19493`，运行账号 `hope_runtime`）；Nuxt 4 生产构建 `apps/web/.output/server/index.mjs`（`127.0.0.1:13093`，`NUXT_API_BASE_URL=http://127.0.0.1:19493`）。
- **业务夹具边界**：仅以 SQL 写入主体/部门/账号与角色绑定/客户/合同/披露/应收计划与应收源单；全部对账单生成（014）、发布（035）、异议（017）、确认（018）、恢复（036）、替代（037）、异议接办与解决（038/039）均走真实 HTTP API；另 1 处负向夹具手工将草稿改为 published 以验证 037 的 publish 凭据硬条件，并在 24.3 记录。
- **本地门禁（全部通过）**：
  - `python3 scripts/ci/check_docs.py` 通过；（`docs/requirements`）`sha256sum -c SHA256SUMS.txt` 13/13 通过。
  - `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets` 均 `rc=0`；`cargo test --workspace` 全绿 **107** 项（31 个测试目标，含 `b4_s3_integration` 4 项）。
  - `pnpm install --frozen-lockfile`（离线 store）`rc=0`；`pnpm -r typecheck` 通过；`pnpm -r test`：web 25 文件 **270** 项、admin-web 42 文件 **363** 项全过；`pnpm -r build` 通过。
- **独立探针结果**：API 黑盒探针 **84/84** 通过；Nuxt SSR/BFF 实测 **12/12** 通过；迁移专项 **23/23** 通过。证据归档 `/home/trae/b4-s3-verify-evidence/`（`probe-results.json`、`ssr-results.json`、`probes/*.py|sh`、`logs/*.log`、`fixtures.json`）。

### 24.3 重点 1：替代无双空窗、窗口期与确认顺序（`REQ-06`、`API-06-014/018/035/036/037`、`06_037_GUARD`、`06_018_OLD_REVISION`、`06_018_DISPUTE_OPEN`）

- **037 守卫（绝无空窗）**：A1-V1 published（rv2）+ A1-V2 草稿时，`a05` 替代 -> **409 `06_037_GUARD`**，A1-V1 仍 published/rv2；A2-V1 confirmed（rv3）+ A2-V2 仅手工置 published **无 publish 凭据**时，`a07` -> **409 `06_037_GUARD`**，旧版仍 confirmed；恢复草稿并走真实 035 后替代成功。另测 014 同区间无 `previous_id` -> 409 `06_014_GUARD`。
- **状态边与白名单**：published 用 `a06` -> 422 `06_037_STATE`；非白名单 `sm0621-1-a02` 被拒且旧版状态不变（`fin_ops` 因未授该动作权限得 403，未进入流转；白名单外动作无任何落库）；`sales_u` 替代 403；`finance_lead` 替代已发布旧版 `a05` 403（仅增量授 a07），对已确认旧版 `a07` 成功 -> replaced/rv4，证明 `finance_lead` 仅多 a07；`fin_ops` 对已发布旧版 `a05` 成功 -> replaced/rv3。037 幂等重放返回同 `history_id`，同幂等键异参 409 `KEY_CONFLICT`；审计 `changes` 含 `replaced_confirmed` 与 `new_statement_id`（A2 已确认旧版为 true，A1 已发布旧版为 false）；A2-V1 历史 `confirm` 凭据在替代后仍保留。
- **窗口期可见**：A1-V2 发布前 015 仅见 V1、016(A1-V2) 422 `06_016_STATEMENT_HIDDEN`；发布后 015 同时返回 A1-V1 与 A1-V2（均 published），016 两者均 200 且 12 字段完整；A1-V2 经 017 转 disputed、038/039 解决后，036 以缺少 conclusion 拒 422、补齐后 disputed->published/rv4，之后 018 确认成功 -> confirmed/rv5，凭据/审计落库且幂等重放不重复。
- **确认优先级逐顺位反例**（A1-V1/V2 窗口期与最终态）：
  1. 可见性最先：B 客户（跨客户）对 A1-V1 确认（即使 If-Match=999）-> 422 `06_016_STATEMENT_HIDDEN`，`details` 不存在，响应无单号/金额，`no-store`。
  2. 旧版/更高版本与 `body.revision` 次之：A 客户确认 A1-V1（If-Match 过期 999 / 正确 2 / body.revision=99 / 正确 1）均先 409 `06_018_OLD_REVISION`，`details` 严格为 `{chain_key, statement_no, latest_revision, latest_statement_id, revision, statement_id}` 6 键，`latest_statement_id=A1-V2`、`latest_revision=2`；当时 A2 链已有 rev3，证明只取本链最新可见版。A1-V1 最终 replaced 后过期 If-Match 仍 409 OLD_REVISION；A2-V1 replaced 的 `details` 指 A2-V3 rev3，不串 A1。
  3. `If-Match`：最新版缺 -> 428 `VERSION_REQUIRED`；过期 -> 412 `STALE_VERSION`。
  4. 未决异议：A1-V2 有两笔 open 异议时确认 -> 409 `06_018_DISPUTE_OPEN` 且无 `details`（早于状态 422）。
  5. 状态错：无未决异议但 disputed 时确认 -> 422 `06_018_STATE`；已确认再确认 -> 422 `06_018_STATE`。

### 24.4 重点 2：门户多链、字段白名单、缓存与 SSR、隔离与普通成员（`API-06-015/016/018`、`UI-06-10`）

- **多链精确切换**：同客户 A / 同主体 E1 下构造 A1（rev1-2）与 A2（rev1-3）两条链；015 返回 5 条记录、2 个不同 `chain_key`、2 个不同 `statement_no`，同链各版本 `chain_key/statement_no` 一致，A1 2 条均 active，A2 3 条（含 replaced/published/published）同链；BFF 二次白名单后仍保留 `chain_key` 与 2 条链。BFF 与 `bill-portal.ts` 单测覆盖：`findNewestActiveBillForChain`/`findHigherPublishedBill`/`pickOldRevisionDetails` 仅按 `chain_key` 匹配；无精确匹配（自指/跨链/单号或版本不符/非公开态）安全不跳转；「同主体另一链 rev3 排在首位仍精确命中本链 V2」单测通过（`apps/web/tests/unit/bill-portal.test.ts` D-025 用例、`portal-bills-page.test.ts` P-05c）。
- **字段白名单**：015 每条严格 `{id, statement_no, chain_key, revision, entity_id, currency, closing, status}` 8 字段；016 严格 `{statement_no, chain_key, revision, opening, accrued, adjusted, allocated, closing, advance, overdue, lines, row_version}` 12 字段，`lines[]` 严格 `{seq, line_id, kind, source_no, amount}` 5 字段；API 与 BFF 两层均测。
- **缓存与索引**：API 015/016/018（含 409/422 错误）`Cache-Control` 含 `no-store`；BFF `/api/portal/statements*` 及错误/未登录 401 均含 `Cache-Control: no-store, private, max-age=0`、`Pragma: no-cache`、`X-Robots-Tag: noindex, nofollow, noarchive`；SSR `/portal/bills` 302 与 200 均含同组头。
- **SSR 边界**：未登录 GET `/portal/bills` -> **302** `Location: /portal/login?return_path=/portal/bills`；员工 `fin_ops` Cookie -> **302** 拦截；客户 `pa_admin` -> **200**，HTML 含 `data-testid="portal-bills-page"` 与 `bills-list-loading` 加载壳，不含任一 `statement_no`、`AR-S3-*` 来源单号、金额 `30000/45000/30000.00/45000.00`、已渲染 `bill-card-<uuid>`、异议 reason/decision，证明仅 SSR 壳、数据在客户端私有取数。
- **跨客户与实体范围**：`pb_admin` 对 A1-V1 016/018 均 422 `06_016_STATEMENT_HIDDEN`、无 `details`、响应体无金额/单号、仍 `no-store`；BFF 同码且无 `details`；BFF 旧版确认 409 只白名单透传 6 键 `details`。`pb_admin` 传 `entity_id=E1` 筛选 015 -> 422 `06_015_STATEMENT_SCOPE`，`pa_admin` 传 E1 -> 200 且全部属 E1。
- **普通成员确认 403 不落库**：`pa_plain` 仅授 `fin_statement:portal_list`/`portal_read`（有披露），015/016 均 200；018 确认 -> **403**，A1-V2 `row_version`/`status` 未变、`fin_statement_action` 无该账号 confirm 记录。BFF 写请求缺 `X-CSRF-Token` -> 403 `CSRF_REQUIRED` 且不落库。

### 24.5 重点 3：异议累计/自环、038/039 与 087 字段模式（`API-06-017/038/039/087`、`SM0623-1`、`06_017_DISPUTE_EXCESS`）

- **017 累计与自环**：A1-V2 行金额 30000.00；缺 If-Match -> 428、过期 -> 412；`pa_disputer` 首笔 5000（published->disputed，父 rv+1）、A 客户追加 25000（disputed 自环，父 rv/status 不变）合计恰等于 30000.00 成功；第三笔 0.01 -> **422 `06_017_DISPUTE_EXCESS`**，行下争议仍 2 条；跨版本行 -> 422 未新增；replaced 版本提异议 -> 422 `06_017_STATE`。全程账单 opening/accrued/adjusted/allocated/closing 口径不变；首笔生成 `desk_todo(fin_dispute, dispute_handle, open)` 并写审计。
- **038/039 不动父版本**：fin_ops 对 D1 `038 a01` open->processing（rsv+1）、`039 a02` 缺 conclusion -> 422、补齐后 processing->resolved 并写 `decision/resolved_at`；D2 同步办结；全过程 A1-V2 的 `status=disputed`、`row_version=3` 始终保持不变（随后 036 才使父版本变为 published/rv4）。
- **087 field_modes**：
  - `fin_ops`（finance）调 `/api/v1/staff/records/sys-audit` **403**（无 sys_audit 权限），但 087 D1 详情 **200** 且 `reason`/`decision` 与原文逐字相等；`fin_lead`、`aud_viewer` 同为全文；响应不附 `field_modes` 元数据。
  - `fin_masked`（显式 masked）与 `fin_default`（规则 `field_modes={}` 缺省）返回 `"首字符+***"`（`独***` / `独***`）且不等于原文、不包含原文；`fin_hidden`（显式 hidden）响应省略 `reason`/`decision` 键，仅保留状态等字段，不返回掩码冒充原文。
  - 跨客户/跨主体：E2 主体财务 `fin_other` 访问 E1 客户异议 -> **404 `06_087_HIDDEN`**，响应无原文/掩码/键；无权限 `sales_u` 同样 404 `06_087_HIDDEN`。
  - 前端核对与单测：`apps/admin-web/src/lib/financeS3Rules.ts` 的 `dispute087FieldView` 区分 full/masked/hidden/empty，`isMaskedFieldText` 对任何 `***` 结尾值保守判为非原文；`financeS3.spec.ts` D-025/087 4 项及 `financeStatementsView.spec.ts` S3-15（不读 062 残留或 sys_audit）在 `pnpm -r test` 中通过。

### 24.6 重点 4：迁移 0018/00500、两次幂等、回填、回退重放与账号分离

> 文档所称迁移「0018」与「00500」分别为 `migrations/20261226000400_b4_finance_statement.sql` 与 `migrations/20261226000500_b4_finance_statement_contract_fix.sql`（全库共 20 个迁移）。

- **两次幂等**：全新 `qa_mig` 连续两次 `hope-migrate migrate` 均 `rc=0`，`_sqlx_migrations=20`、`DISTINCT version=20`，00400 与 00500 各 `success=1`；重放后再次 `migrate` 仍 20 条不变（无重复/无破坏）。
- **0018 权限种子**：finance 四资源共 16 条（fin_statement list/read/create + a01/a03/a05/a06/a07；line list/read；dispute list/read + sm0623-1-a01/a02；action list/read）；finance_lead 9 条（四资源 list/read + fin_statement `sm0621-1-a07`）；sales 等非财务角色非 list/read 规则 0 条；auditor 既有 8 条保留。
- **00500 字段模式**：finance/finance_lead/auditor 的 `fin_dispute:read` 3 条规则 `field_modes` 均含 `fields=[reason,decision]`、`modes=[full,full]`。
- **回退与实际回填重放**：在 `qa_mig` 写入两条替代链（A 链 3 版、B 链 2 版，初始 `chain_key` 故意置为各行自身/错误值）后，依次执行 `b4_finance_statement_contract_fix_rollback.sql` **两次**（幂等）与 `b4_finance_statement_rollback.sql`：`chain_key` 列与 `ix_fin_statement_chain_key` 删除；3 条 field_modes 还原 `{}`；00500 迁移记录删除；0007/0010 S3 规则清零；auditor 8 条与 5 条业务账单保留；00400 迁移记录删除。随后 `hope-migrate migrate` 两次重放（00400 再 00500）：迁移恢复 20 条、finance 16 + finance_lead 9、field_modes full 3 条；**回填结果** A 链 3 版 `chain_key` 全部为根 A1（`3333...0001`）、B 链 2 版全部纠正为根 B1（`3333...0101`）；`chain_key` 为 NOT NULL 且 `ix_fin_statement_chain_key (chain_key, revision)` 存在。
- **账号分离**：`hope-migrate check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`；以 `hope_runtime` 实际执行 `CREATE TABLE` 与 `ALTER TABLE ... ADD COLUMN` 均 `permission denied`，执行 `UPDATE fin_statement` 正常返回 1（DML 可用、DDL 不可用）。

### 24.7 重点 5：范围外无假入口、`API-06-019` 与决策编号

- **API-06-019**：`pa_admin` 调 `GET/POST /api/v1/portal/statements/{id}/documents` 均 **404**；数据库中不存在 `fin_statement_binding` 表，`fin_statement%` 表无 `binding` 列。
- **范围外无假入口**：`FinanceStatementsView.vue`、`components/finance/s3/*`、`financeS3Catalog.ts`、门户账单页与 `bill-portal.ts` 中「导出/Excel/PDF/附件/线下回签/逾期提醒/代客」仅出现在“不提供/不加载/无控件”的说明性文字；扫描 `el-button/el-upload/button/a/router-link` 无对应可交互入口；S3 路由仅 UI-06-09；门户账单无上传控件。API 路由中不存在 S3 的导出/附件/回签/代客确认/提醒 Worker 接口（既有 `fin_dunning` 属 S2 应收提醒、`/portal/contracts/{id}/documents` 属 B3 合同文档，均不属 B4-S3 范围）；`apps/worker` 无对账单逾期提醒任务。
- **决策唯一**：`docs/PROJECT.md` 决策表共 22 条定义行，无重复 ID；`D-024`（行 152）与 `D-025`（行 153）各 1 条定义，其余出现均为引用，无重号。

### 24.8 非阻断观察、未测项与状态

- **OBS-24-01（非阻断，错误码层级）**：037 非白名单动作（`sm0621-1-a02`）由 finance 账号调用时在权限层即被 403 拒绝（未进入白名单分支），状态与版本均未变化；契约只要求白名单仅允许 a05/a06/a07，未规定非白名单动作的固定错误码，不构成放行风险。
- **OBS-24-02（非阻断，SSR 静态样式名）**：SSR HTML 中出现 `.bill-card-*` 等 CSS 类名（来自样式表/模板字符串），但不存在 `data-testid="bill-card-<uuid>"` 已渲染卡片节点、金额、单号或业务文案，不构成数据泄露。
- **OBS-24-03（已知边界，非阻断）**：087 响应不附 `field_modes` 元数据，前端以「键省略 / 首字符+`***` 形态 / 全文」判定并保守把任何 `***` 结尾值视为非原文；与 D-025 边界说明一致，独立探针已验证 API 不会将掩码值当原文返回。
- **未测项**：未做性能/负载压测、生产部署/高可用/备份恢复演练（按要求不在本轮范围）；未独立执行 04 的 Chrome 端到端截图走查（其证据仅作参考，不作为放行依据；本轮以真实 API 黑盒、真实 Nuxt 生产 SSR/BFF、Node 单测与源码核对覆盖 UI-06-09/10 关键行为）；未真实接入 OSS 对象存储（S3 无附件/文件链路）；037 显式传入 `approval_id` 的审批绑定消费由既有 `b4_s3_integration` 覆盖，未另做独立黑盒反例。
- **状态**：按指令将 `docs/PROGRESS.md` B4-S3 后端与前端两行转「已验收」（验收人 05，验收日期 2026-12-26，依据本节 §24），并同步批次「财务与激励」摘要；未合并 main、未打 tag、未部署。证据归档 `/home/trae/b4-s3-verify-evidence/`。


## 25 B5 S1 模块 10 审批中心前后端独立验收（首验 5 阻断；2026-12-27 复验通过）

- **验收对象**：`b5/frontend` 提交 `1e21f91cf0e23992446ab5c2e5ccbd0f84c241db`（含普通合并的 `b5/backend` 提交 `fa77e36c624b4ee5ee7c8361e1383d10c0d7d46f`）。范围 `docs/PRODUCT.md` §12 模块 10（UI-10-01～08 共 8 页、API-10-001～052 正式 52 项 + 补口 053～056、8 组状态机）与 `docs/TECH.md` §21；13 份 V1.0 正式需求 `SHA256SUMS.txt` 13/13 通过。验收方式：独立隔离 PostgreSQL 18 空库迁移与回退、迁移/运行账号分离、独立编译启动 `hope-api`、独立 Python HTTP+SQL 黑盒探针（不使用 04 的 E2E/测试证据，不修改被测实现）；未合并 main、未打 tag、未部署。
- **验收人/日期**：05 独立质量与安全，2026-12-27（北京时间）。
- **复审更新（2026-12-27）**：被测 `b5/frontend` `2e8c38cc2463a09ee70262e9e18b48e9cd8c7fa4`（普通合并 `b5/backend` `3fcbfd29905e9693519e96c51a86aa7e9d870613`）；首验 5 项阻断已整改，同套独立探针 **153/153 通过**，复审**通过**，详见 §25.6。

### 25.1 结论

> 本节以下为首验记录（保留追溯）；2026-12-27 复验结论见 §25.6，首验阻断 Q-01～Q-05 已全部关闭。

**首验不通过，5 项阻断（Q-01～Q-05），B5-S1 后端与前端两行不转「已验收」，退回 03/04 整改。** 独立探针 **132 项断言，127 通过、5 失败**；失败项归并为 5 个阻断（3 个接口行为/契约阻断 + 2 个 020 恢复前置/入参阻断）。已独立确认通过的关键点：

1. **`If-Match` 与真实条件更新**：对 19 个写接口逐一实测，缺头 **19/19 返回 428**、非法头 `abc` **19/19 返回 422**；002 过期版本 412 且 `details.current_row_version=1`；017/018 过期 412 时数据库状态保持原值；002 旧版本 412、当前版本 200；015/016 旧版本 412、当前版本 200；007 过期 412 且任务保持 `pending`；012/050/055 过期均 412；并发同一任务 `decide` 恰 1 个 200、另 1 个 409/412，仅 1 条 `sm1006-1-a06` 动作、原单只锁定一次。
2. **044 与对象隔离**：审批人读取本人待办 044 返回 200 且含 `instance_id`/`state=pending`；无关用户读任务 403/404、非申请人读实例 404 `10_041_HIDDEN`；非归属人办理任务 403 且任务不变；010/053/055 越权均 403/404；056 非申请人按原单查询 404。**但同实例另一审批人读取非本人任务详情返回 200，见 Q-01。**
3. **`/records/*` 状态码**：14 个资源 × 3 角色（wfadmin/approver1/applicant2）× 列表/详情共 **84 次真实请求全部仅返回 200/403/404，无 500**；无权限列表 403 `FORBIDDEN`、有权限不存在对象 404 HIDDEN；非相关人按 `instance_id` 查 `wf-action` 返回空列表不泄露，申请人可读本实例动作历史。
4. **012 核实与 013 重试**：非 `unknown` 执行项（success/failed）再核实 422 `10_012_STATE`；不存在证据 UUID 409 `10_012_PROOF_CONFLICT`、非 UUID 证据 400 BAD_REQUEST、`isolated` 非 ready 凭据 409、伪造 `business_ref` 409、原单被其他审批锁定 409、超长 `business_ref` 422，全部非 500 且失败不推进 `row_version`；真实核实器在 Applied+ready 时落 `success`/`sm1014-1-a04`/`row_version=2` 并回填 canonical `business_ref=ct_version:<id>`（049 重读一致），NotApplied 时落 `failed`/`sm1014-1-a06` 且不伪造 `business_ref`；013 对 `unknown` 422 `10_013_RESULT_UNKNOWN`、对已 success 422 `10_013_STATE`、原授权版本变化 409 `10_013_SOURCE_STALE`、恢复源版本后重试成功且 `attempts=2`；049 非宽视图隐藏内部 `last_error`。
5. **018 paused→disabled 与 019**：发布态 018 走 `sm1002-1-a03`；017 暂停返回 `paused`/`a02`/`row_version=3`；018 对 `paused` 使用固定尾码 `sm1002-1-a03` 请求返回 200 且 `action_code=sm1002-1-a04`、`state=disabled`、`row_version=4`；`disabled` 调 019 返回 422 `10_019_STATE`；019 在 `paused` 上恢复为 `published`/`a05`/`row_version=4`。
6. **002 `name`/`field_modes` 往返与发布前置**：002 保存节点 `name` 与 `field_modes` 后 051 编辑器回读完全一致（`{"fixed_amount":"masked","parties":"hidden"}`）；`field_modes` 未声明字段、非法模式、节点名超长均 422；仅 start/end 草稿可保存 200，003 模拟 `passed=false` 且 issues 含「审批节点」，004 发布返回 422 `10_004_GRAPH_INVALID`（强制至少 1 个 approve 节点）。
7. **050 冷却**：首次催办 200 带 `retry_at`；冷却内再次催办返回 **429 `10_050_REMIND_LIMIT`**，响应头 `Retry-After`（1..1800 且实测 ≥1700s）与 `details.retry_after_secs` 一致且含 `retry_at`；过期 `If-Match` 优先于冷却返回 412；已通过实例返回 422 `10_050_STATE`。**但请求字段与事件/通知契约不符，见 Q-04/Q-05。**
8. **`sequential` 逐个激活**：初始仅 approver1 有 1 条 pending，approver2/03 的 014 列表为 0 且不报 409；approver1 同意后仅 approver2 出现 1 条；approver2 同意后仅 approver3 出现 1 条；approver3 终批后实例 `approved`、原单 `ct_version` 锁定 `approval_id=实例`、生成 success 执行项并回填 `ct_version:<id>`。
9. **052 游标**：对 applicant 全部实例（含 SQL 制造的 `created_at` 两两相同 tie）按 `limit=2` 完整遍历，`seen == 全部实例`、无重复无遗漏、不含 applicant2 实例、顺序严格 `created_at DESC,id DESC`；非法游标 400 `10_052_CURSOR`、未知筛选参数与 `limit=0` 均 422 `10_052_FILTER`。
10. **幂等、并发与日志**：006 同幂等键重复提交返回同一 `instance_id` 且只建 1 实例、同键异参 409 `KEY_CONFLICT`、新键在途重复 409 `10_006_APPROVAL_DUP`；并发同幂等键提交均 200 且同一实例、仅 1 条实例；并发办理同一任务恰 1 个成功；日志不含明文口令/`hope_session=`/`Bearer `/`Authorization`、无堆栈/SQL 泄漏，含 `request_id`/`method`/`path`/`status`/`duration`，`sys_audit` 已记录 wf 审计事件。
11. **前端门禁**：`apps/admin-web` `vue-tsc --noEmit` 0 错误；`vitest run` **47 个测试文件 429 项全部通过**（138 个 suite）；全局覆盖率 lines **99.57%** / branches **91.94%** / functions **99.62%** / statements **99.57%**；`pnpm build` 成功 14.23s；`workflowRoutes.ts` 注册 UI-10-01～08 共 8 个页面路由且对应视图文件齐全。

### 25.2 独立环境与门禁实测

- **环境**：Rust stable `rustc 1.100.1 (20ddd0171 2026-11-25)` / cargo 1.100.1（`RUSTUP_TOOLCHAIN=stable`，C 链接器经 `/home/trae/cc` 包装器可用）；Node `v24.24.0`、pnpm `10.12.4`；PostgreSQL 18（`/home/trae/pg/usr/lib/postgresql/18/bin`，本机新集群 `127.0.0.1:55493`，独立角色 `hope_migrator`/`hope_runtime`，空库 `hope_qa` 与回退演练库 `hope_rb_qa`）。
- **服务与夹具**：`target/debug/hope-api` 以运行账号 `hope_runtime` 启动于 `127.0.0.1:18089`，日志 `/home/trae/b5-s1-verify-evidence/api.log`；体系/账号/角色绑定、合成 `crm_customer`/`ct_contract`/`ct_version`、`sys_file(ready|isolated)`、`unknown` 执行项与作废原单等负向前置由 SQL 写入独立 QA 库并在探针中明示；所有审批主链路（建模板/版本/模拟/发布/提交/办理/条件更新/催办/核实/委托/抄送/游标/并发）均走真实 HTTP API。
- **本地门禁（全部通过）**：
  - `python3 scripts/ci/check_docs.py` 通过；`docs/requirements` `sha256sum -c SHA256SUMS.txt` 13/13 OK。
  - `cargo fmt --all -- --check` rc=0；`cargo clippy --workspace --all-targets --all-features -- -D warnings` rc=0；`cargo build --workspace --all-targets` rc=0；`cargo test --workspace` **34 个测试目标 121 项全过（0 失败）**，其中 `b5_s1_workflow_integration` 9 项通过。
  - `apps/admin-web`：`pnpm install --frozen-lockfile`（离线 store）成功、`pnpm typecheck` 0 错误、`vitest` 47 文件/429 用例全过、`pnpm build` 成功；覆盖率汇总见 §25.1 第 11 项。
- **迁移与账号分离**：空库 `hope_qa` 迁移成功且再次 `migrate` 幂等，共 **26** 条迁移（含 5 条 B5 迁移）；`hope_rb_qa` 空库迁移后执行 `scripts/db/b5_s0_rollback.sql`：表 **219→168→219**、B5 角色 **19→0→19**、规则 **1543→1004→1543**、B5 迁移记录 **5→0→5**，索引 `uq_wf_instance_04` 删除/重建且 `wf_instance` 的 `version_id/dept_id/prior_id/ended_at` 4 列保留，回退后重放 `migrate` 恢复一致；`check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0`/`account separation ok`；运行账号 `CREATE TABLE` 被拒（`permission denied for schema public`），业务表 `SELECT` 正常。
- **独立探针**：Python 探针 `/home/trae/b5-s1-verify-evidence/probe.py` 覆盖 S1 If-Match/模板/状态机、S1O 主管权限观测、S2 044/records/隔离、S3 串签、S4 游标、S5 催办、S6 核实/重试、S7 委托/抄送/撤回/补充、S8 恢复/终止、S9 并发/幂等、S10 日志/审计；结果 **132 项断言：127 通过，5 失败**，明细见 `probe-results.json`/`probe-final.log`。证据归档 `/home/trae/b5-s1-verify-evidence/`（`probe.py`、`probe-results.json`、`probe-final.log`、`api.log`、`cargo-test.log`、`vitest.json`、`vitest-run.log`、`admin-web-typecheck-build.log`、`gate-docs-migration.log`）。

### 25.3 首验阻断项清单（均已由 §25.6 关闭，保留退回依据）

- **Q-01【阻断｜03 后端｜对象级越权】API-10-044 任务详情同实例非本人任务可读（`GET /staff/records/wf-task/{id}`）**
  - **复现**：会签（all）节点配置 approver1、approver2；applicant 提交生成同实例 2 个 pending 任务 t1（`assignee_id=principal_id=approver1`）、t2（approver2）；用 approver2 令牌请求 `/api/v1/staff/records/wf-task/{t1.id}`，实测 **HTTP 200**，返回 t1 详情（`assignee_id=approver1`、`state=pending` 等）；同角色 014 列表仅显示 t2，不显示 t1。
  - **期望**：按 [docs/PRODUCT.md](PRODUCT.md) §12.4.2（`wf-task` 非管理员强制 `assignee_id == principal.employee_id OR principal_id == principal.employee_id`（或有效受托范围））与 §12.5.2 UI-10-05，非本人且非委托人应返回 **404 `10_044_HIDDEN`**，不得读取他人任务详情。
  - **定位**：`crates/workflow/src/query.rs` `get_record` 第 590-609 行对带 `instance_id` 的资源（含 `wf_task`）仅判断「本实例存在任一 assignee 为本人任务」即放行，应为任务行级本人/受托判断；列表 `scope_clause` 已按行级正确限制，详情与列表口径不一致。
- **Q-02【阻断｜03 后端｜恢复前置缺失】API-10-020 对已作废原单的 paused 实例仍恢复成功（B5M10-30）**
  - **复现**：发布模板→applicant 提交或单实例 `processing`→管理员 017 暂停版本使实例 `paused`；SQL 将 `ct_version.state='void'` 且 `row_version=row_version+1` 模拟原单作废；supervisor 以当前 `If-Match` 调 `POST /staff/actions/wf-instance/{id}/sm1006-1-a05`，实测 **HTTP 200 `action_code=sm1006-1-a05`、`state=processing`**；实例未保持 `paused`。
  - **期望**：按 [docs/PRODUCT.md](PRODUCT.md) §12.5.2 UI-10-04/020 与验收场景 `B5M10-30`，服务端须重验原单存在且有效/版本兼容，不满足返回 **409 `10_020_GUARD`**（或按合同 422 状态错误），实例保持 `paused`。
  - **定位**：`crates/workflow/src/service.rs` `resume_instance`（第 2909 行起）仅做 `paused` 状态、挂起原因与审批人可用性检查，未调用原单/绑定快照重验。
- **Q-03【阻断｜03 后端 + 04 前端适配｜入参校验缺失】API-10-020 缺少必填 `reason` 仍恢复成功**
  - **复现**：对合法 `paused` 实例不带请求体调用 020（`If-Match` 当前版本），实测 **HTTP 200** 恢复为 `processing`，响应 `action_code=sm1006-1-a05`；handler 无 `ApiJson` 提取器，`reason`/`evidence_ids` 被整体忽略。
  - **期望**：按 [docs/PRODUCT.md](PRODUCT.md) §12.5.2（020 入参 `reason: 字符串≤500*` 必填、`evidence_ids: UUID[]`）与正式 API-10-020，缺 `reason` 应返回 400/422 拒绝恢复，并按规定写入失败审计；合法请求须落审计与证据校验。前端 020 调用需同步发送 `reason`。
- **Q-04【阻断｜03 后端 + 04 前端适配｜接口字段契约不符】API-10-050 催办不接受契约字段 `reason`**
  - **复现**：对含 pending 待办的 `processing` 实例以当前 `If-Match` POST `{"reason":"按合同字段催办"}`，实测 **HTTP 400 `BAD_REQUEST`**，消息 `unknown field reason, expected message`；改用 `{"message":"..."}` 或 `{}` 才返回 200。前端 `apiWorkflow.ts` 实际发送 `message`。
  - **期望**：按 [docs/PRODUCT.md](PRODUCT.md) §12.5.2 API-10-050 与正式 API-10-050，Body 字段为 `reason`（选填，≤300），应接受 `{"reason":"..."}` 返回 200 并落对应字段；如确认改名须走文档变更评审而非仅前端适配。定位：`crates/workflow/src/service.rs` 第 199 行 `RemindReq { message }`（`deny_unknown_fields`）、`apps/api/src/handlers/workflow.rs` 第 1033 行。
- **Q-05【阻断｜03 后端｜事件/通知契约缺失】API-10-050 催办未写入 `sys_event` 与站内通知**
  - **复现**：成功催办 200 后查询当前步骤 `SELECT count(*) FROM sys_event WHERE event_code='wf.approval.remind' AND object_id='<当前 wf_step.id>'`，实测催办前后均为 **0**；代码仅写入 `wf_action` 与 `sys_audit`，无站内通知。探针实测 `before=0, after=0`（step_id `01a2b63b-a6a4-7daf-ac18-a214e58b8830`）。
  - **期望**：按 [docs/PRODUCT.md](PRODUCT.md) §12.5.2 API-10-050 约定，催办须写入一条 `sys_event`（`event_code='wf.approval.remind'`、`object_type='wf_step'`、`object_id=当前步骤 id`、`source_revision=当前步骤 round_no`、`snapshot={instance_id,pending_task_count}`），并生成站内通知投递给全部 pending 待办处理人；冷却判定应以该契约事件为源。定位：`crates/workflow/src/service.rs` `remind`（第 3251 行起）无 `sys_event`/通知写入。

### 25.4 `wf_supervisor` 权限判定与观察项

- **OBS-25-01（非阻断｜属最小权限设计，建议后续确认操作可达性）**：经独立库查询与 HTTP 实测，种子 `wf_supervisor` 确有 `015～019`（模板停用/恢复、版本暂停/停用/恢复）与 `020/021/027/041`；对 `wf-instance` 详情（041）实测 **200**，对 `records/wf-template`、`records/wf-version` 的列表与详情（022/023/036/037）实测 **403 `FORBIDDEN`**（04 备注中「无 036/037/041」的 041 部分与实测不符，041 已授予）。主管仍可先以错误 `If-Match` 触发真实 412 取 `details.current_row_version=3`，再重试 018 成功（200 `state=disabled`、`action_code=sm1002-1-a04`），015 停用/016 恢复均 200；`wf_supervisor` 模板操作在 `docs/PRODUCT.md` §12.4.2 仅为建议岗位角色模板，未明确要求模板/版本只读权限，且未授予宽读不构成越权或安全放宽。**判定：属最小权限预期内的设计，记为观察项，不列阻断、不改权限**；建议 02/03 后续确认流程主管在 UI-10-01 是否需要 022/023/036/037 只读以便选择对象（当前页面列表会 403，只能凭 ID + 412 兜底操作）。
- **OBS-25-02（非阻断｜时间精度展示）**：055 重复标记已读时数据库 `read_at` 保持不变（`14:41:34.330253+08` 前后一致），但首次响应返回纳秒精度 `...330253008Z`、重复响应返回入库微秒精度 `...330253Z`，仅为响应序列化精度差异，不构成覆盖或越权。
- **OBS-25-03（非阻断｜范围说明）**：`wf_*` 表无站点/签约主体维度的字段，本轮对象隔离按申请人、任务办理人、委托受托人、抄送收件人与角色/员工归属验证；未发现跨站点/跨主体入口。012 因 `B5-BLK-02` 附件上传基座未批，按页面提示口径以 SQL 预置 `sys_file` ready/isolated 行验证真实核实器与拒绝路径。

### 25.5 未覆盖项、CI 与状态

- **未覆盖/未做项**：未独立运行 Chrome 端到端浏览器走查（前端以路由/视图静态核对、`vue-tsc`、429 项官测与生产构建覆盖，04 的截图不作为放行依据）；未真实接入外部执行器/Worker 轮询与 013 多实例并发重试端到端；未做性能压测（`B5-BLK-04` 负载基线与环境未批）；未对 56 个 API × 全部角色/筛选组合穷举（重点写接口 If-Match 19 项矩阵、14 资源 × 3 角色 records 矩阵、8 组状态机关键边与 52/53/54/55/56 主链路已测）；9 项冒烟/401 异常边界、登录/会话、其他模块回归不在本轮范围。
- **CI**：远端 GitHub Actions run `52068658982`（`https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/actions/runs/52068658982`）终态 **success / completed**，`headSha=1e21f91cf0e23992446ab5c2e5ccbd0f84c241db`、`headBranch=b5/frontend`，4 个 job（文档检查、Rust、Node、B5 等等）均 success；本地独立门禁结果与其一致（见 §25.2）。
- **首验状态（历史，已被 §25.6 复审更新）**：按指令只修改 `docs/PROGRESS.md` B5-S1 后端与前端两行，状态由「待验收」改为「阻断（05 验收不通过）」并按 `check_docs.py` 允许状态列值列 Q-01～Q-05 与 §25 引用；不转「已验收」，退回 03/04 修复后由 05 复验。首轮未修改任何被测实现、未合并 main、未打 tag、未部署。首验证据归档 `/home/trae/b5-s1-verify-evidence/`。

### 25.6 复审结论（2026-12-27，通过）

**通过。** 被测 `b5/frontend` `2e8c38cc2463a09ee70262e9e18b48e9cd8c7fa4`（普通合并 `b5/backend` `3fcbfd29905e9693519e96c51a86aa7e9d870613`；后端修复 `3fcbfd2`，前端适配 `4eea69071dc7b9f05f3745631a3b1edb5f135da5`）。按 05 首验同一套独立探针与门禁重跑：**153 项断言 153 通过、0 失败**，首验 Q-01～Q-05 全部关闭，无新阻断项；B5-S1 后端与前端两行转「已验收」。

- **独立环境与门禁（全部重跑）**：全新隔离 PostgreSQL 18 `127.0.0.1:55494`（`hope_qa`/`hope_rb_qa`；`hope_migrator` 与 `hope_runtime` 分离），新编译 `hope-api` `127.0.0.1:18090`（仅运行账号 `DATABASE_URL`）；空库迁移两次幂等，回退演练 **219→168→219 表、19→0→19 B5 角色、1543→1004→1543 规则、5→0→5 B5 迁移、`uq_wf_instance_04` 删除/重建、`wf_instance` 4 个增量列保留**，`check-separation` 输出 `violations=0` / `account separation ok`，运行账号 `CREATE TABLE` 被拒（`permission denied for schema public`）；`check_docs.py` 与 13/13 `SHA256SUMS.txt` 通过；`cargo fmt --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets` 全过；`cargo test --workspace` **34 个目标 123 项全过**（含 `b5_s1_workflow_integration` 11 项）；`apps/admin-web` `pnpm install --frozen-lockfile`、`vue-tsc --noEmit`、`pnpm test` **47 文件 434 用例全过**、`pnpm build` 成功，覆盖率 lines **99.58%** / branches **91.92%** / functions **99.62%** / statements **99.58%**。
- **Q-01 已关闭（044 任务行级隔离）**：会签同实例 2 待办，approver2 读 approver1 任务 `GET /staff/records/wf-task/{t1}` 返回 **404 `10_044_HIDDEN`**；approver1 读本人任务仍 200；宽权限 wfadmin 200（流程主管亦 200）；84 次 `/staff/records/*` 14 资源×3 角色矩阵仍仅 200/403/404 无 500。
- **Q-02 已关闭（020 原单失效守卫）**：020 对 `ct_version.state='void'` 与 `'replaced'` 的 paused 实例均返回 **409 `10_020_GUARD`**，实例保持 `paused`、未关 `wf_pause.ends_at`、无 `wf_action` 写入并写拒绝审计（`result='deny'`、`action='wf_instance.sm1006-1-a05'`）。
- **Q-03 已关闭（020 reason 必填与拒绝审计）**：无 Body、`{"reason":""}`、`{"reason":"   "}` 三种请求均 **422 `INVALID_FIELD`**（`errors[0].field='reason'`），每次新增 1 条拒绝审计（3 次共 +3，`changes.code='INVALID_FIELD'`）；拒绝后实例仍 `paused` 且无既成动作；补正 `reason` 后 200 恢复，`wf_action.opinion='补正后恢复'`，成功审计 `changes.before.state='paused'`、`changes.after.state='processing'`、`changes.after.reason='补正后恢复'`。
- **Q-04 已关闭（050 正式字段 `reason`）**：`{"reason":"按合同字段催办"}` 返回 **200**（`reminded=2/notified=2`），`wf_action.opinion='按合同字段催办'`；`{"message":"兼容别名催办"}` 作为兼容别名返回 200 且落 `opinion`；`reason` 301 字 422 `INVALID_FIELD`；未知字段 400/422；过期 If-Match 412 优先于冷却；非申请人 404 不泄露。
- **Q-05 已关闭（050 事件、通知、幂等与冷却）**：首次催办命中 **1 条 `sys_event`** 且 `data.id==event.id`；`event_key='wf-remind:'+request_id`、`event_code='wf.approval.remind'`、`object_type='wf_step'`、`object_id=当前 step_id`、`source_revision=round_no`、`request_id` 一致、`occurred_at/recorded_at` 非空、`snapshot={"instance_id":实例,"pending_task_count":2}`；给全部 2 名 pending 接收人各写 1 条 `desk_todo`（`node_key='wf_remind:<event_id>'`、`round_no`、`status='open'`、`urgency=2`、标题含实例编号与 reason）；同 `Idempotency-Key` 重放返回原事件，事件/通知/动作均保持 1/2/1 不重复；冷却内再次催办 429 `10_050_REMIND_LIMIT` 带 `Retry-After`（与 `details.retry_after_secs` 一致）且不写事件/通知/动作；一人已办后 29m50s 仍 429，恰满 30min 放行并仅通知剩余 1 名 pending 接收人（不 @ 已办人），新事件 `pending_task_count=1`、`notified=1`。
- **三项核对判定**：
  1. **TECH §21.9 `changes.reason` vs 实测 `changes.after.reason`**：实测成功 020 审计为 `sys_audit.changes={"before":{"state":"paused"},"after":{"state":"processing","reason":"..."}}`，顶层与 `changes.reason` 为空，规范读取路径是 `changes.after.reason`；另 422 的字段错误实际在 `errors[0].field='reason'`（`details=null`），非 TECH 所写 `details.field`。判定：**TECH 文档措辞问题，不是实现缺陷**（审计结构沿用全局 before/after 标准，reason 已完整落库可追溯；建议 03 仅修订 TECH 文案，不阻断验收）。
  2. **429 与 404 拒绝是否写 `sys_audit`**：实测 050 的 429 冷却与 050 非申请人 404 均不新增 `sys_audit`（前后 `delta=0`）；`record_rejection` 统一写 409/412/422/428 业务拒绝（本轮已核实 020 的 409/412/422 与 050 的 422 均有拒绝审计）。429 属限流冷却且不改状态、404 为通用隐藏不泄露存在，按现有 `DIFF-B1-03` 与最小化审计原则无需强制写 `sys_audit`；**记观察项，不阻断**（如需限流审计建议走专门限流日志/指标）。
  3. **050 非申请人通用 404 是否需专属码**：实测返回 `404 NOT_FOUND`（`目标不存在或不可见`），与全局 404 隐藏口径一致，不泄露实例存在；正式 API-10-050 仅定义 409/429 业务码，未定义非申请人专属码。判定：**无需新增专属码，保留通用 404 即可**，记观察项。
- **遗留观察项**：① `wf_supervisor` 缺 022/023/036/037（均 403）、有 015～019/027/041，仍按 §25.4 判最小权限设计/观察项，不改权限；② 055 重复已读响应首/次时间戳纳秒 vs 微秒格式差异（数据库 `read_at` 未变，非覆盖）；③ 未覆盖项同 §25.5（未跑独立浏览器 E2E、真实 Worker/外部执行器、性能压测、56 API×全角色穷举；012 仍以 SQL 预置 unknown/`sys_file` 前置）。
- **CI**：远端 GitHub Actions run `52076416126`（`https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/actions/runs/52076416126`）终态 **success / completed**，`headSha=2e8c38cc2463a09ee70262e9e18b48e9cd8c7fa4`、`headBranch=b5/frontend`，4 个 job（探测业务目录、文档与基线检查、Rust、Node）全部 success，与本地独立门禁一致。
- **状态**：按指令只修改 `docs/PROGRESS.md` B5-S1 后端与前端两行并转「已验收」（未动其他行）；本轮未修改被测实现、未合并 main、未打 tag、未部署。复审证据归档 `/home/trae/b5-s1-rereview-evidence/`（`probe.py`、`probe-results.json`、`probe-rereview2.log`、`api.log`、`cargo-test.log`、`clippy.log`、`gate-docs-migration.log`、`admin-web-*.log`）。

## 26 B5 S2 模块 11 企业知识库前后端独立验收（首验 4 类阻断；2026-12-27 复验通过）

- **验收对象**：`b5/frontend-s2` 提交 `cd4ed4b173ecc963b7c0140c2dec37a4f36fa747`（普通合并 `b5/backend-s2` `157295cd234f4bbb6b4a35ffedde07b23e676456`，合并提交 `709a1e83e54b11a6867a029456bbb6a61cdb60bd`；前端适配 `1d72c8d9187f9234dddb496e3542cf08de4d0c68`；CI 超时修复 `a85eb914eae492f631a50800c16b8061de1d0d4f`）。验收时远端分支头 `826173c9731ff777b075414aeb249780a46af516` 为 `cd4ed4b` 的子提交，`git diff --name-only cd4ed4b 826173c` 仅新增 `evidence/b5-s2-partG/` 18 个证据文件（16 张截图 + 2 个 JSON），非证据文件差异为 0，代码树与 `cd4ed4b` 完全一致。范围 `docs/PRODUCT.md` §12 模块 11（UI-11-01～08 常态 8 页、API-11-001～073 共 73 项、10 组状态机 48 边、15 张 `kb_*` 表）与 `docs/TECH.md` §21；13 份 V1.0 正式需求 `SHA256SUMS.txt` 13/13 通过。
- **验收人/日期**：05 独立质量与安全，2026-12-27（北京时间）。
- **首验（2026-12-27 早先轮次，未改文档）**：独立主探针 400 项断言 **389 通过 / 11 失败**，归并 4 类阻断（B-1 非管理员记录接口缺对象级行范围 8 项、B-2 互链泄露无权目标标题 2 项、B-3 API-11-011 接受草稿修订办结 1 项、B-4 远端 CI run `52112993202` 失败）；另有 4 项观察（分块解析即 ready、070 用 `sys_file.byte_size` 致 hyper panic、036 `result` 落 reason、模块 10 `wf_node.assignee_spec=NULL` 触发 500）。

### 26.1 复验结论

**通过，0 新阻断；B-1～B-4 全部关闭，B5-S2 后端与前端两行转「已验收」。** 用首验同一套独立环境、独立探针与门禁在 `cd4ed4b` 代码树（分支头 `826173c` 仅增证据文件）上重跑：

1. **独立主探针 412/412 通过、0 失败**（首验 400 项中 389 通过 / 11 失败；本轮按新契约加严并新增 12 项断言），**API 覆盖 73/73（001～073 无缺项）**，**`B5M11-01～26` 共 26/26 场景均有断言**，重点分组 `GATE-08` 12 项、`链接` 8 项、`feedback` 7 项、`附件` 14 项、`分级隔离` 29 项、`撤权先于清索引` 18 项全通过，耗时 66.5s，证据 `/home/trae/b5-s2-qa-evidence/logs/reverify-probe.log`、`probes/result.json`。
2. **补充探针 12/12 通过**（首验 11/11），覆盖模板绑定空间送审生成 `approval_id`、`028/029` 双轨守卫 `409 11_028/029_GUARD`、自审阻断与独立审核双向，并新增 `wf_node.assignee_spec=NULL` 送审不再 500 的观察项复验，证据 `logs/reverify-probe-supp.log`、`probes/result-supp.json`。
3. **本地门禁全部通过**：`check_docs.py` 与 13/13 校验和 rc=0；`cargo fmt --check` / `cargo clippy --workspace --all-targets --all-features -- -D warnings` / `cargo build --workspace --all-targets` rc=0；`cargo test --workspace` **136 项通过、0 失败、0 忽略**；`pnpm install --frozen-lockfile` / `pnpm -r typecheck` / `pnpm -r test` / `pnpm -r build` rc=0（`admin-web` 55 文件 541 用例、`web` 32 文件 345 用例全过）。
4. **迁移、回退与账号分离通过**：`qa_b5s2_mig` 连续两次迁移幂等（27 条）；`qa_b5s2_rb` 回退演练 27→26→27，`kb_reviewer` 的 `api.11.072` 规则回退后 0、重放后恢复，`kb_revision.external/human_checked` 列回退后 0 列、重放后 2 列；`check-separation` 输出 `migrator=hope_migrator runtime=hope_runtime runtime_ddl=false violations=0` / `account separation ok`；运行账号读 `_sqlx_migrations` 被拒（`permission denied`）。
5. **远端 CI**：最新 run `52129741199`（`https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/actions/runs/52129741199`）终态 **success / completed**，`headSha=826173c9731ff777b075414aeb249780a46af516`、`headBranch=b5/frontend-s2`，4 个 job（探测业务目录、文档与基线检查、Rust、Node）全部 success。`cd4ed4b` 对应 run `52129610724` 因随后 push `826173c`（仅证据文件）被自动取消（cancelled），最新成功 run 的代码树与 `cd4ed4b` 完全一致。

### 26.2 独立环境与复验范围

- **环境**：Rust stable `rustc 1.100.1 (20ddd0171 2026-11-25)` / cargo 1.100.1（`RUSTUP_TOOLCHAIN=stable`，C 链接器 `/home/trae/cc`）；Node `v24.24.0`、pnpm `10.12.4`（`/home/trae/node24/bin`）；全新隔离 PostgreSQL 18.7 集群 `127.0.0.1:55511`（库 `qa_b5s2` 主验收、`qa_b5s2_mig` 幂等、`qa_b5s2_rb` 回退演练；角色 `hope_migrator` 与 `hope_runtime` 分离）。
- **服务与夹具**：`hope-api` 以运行账号 `hope_runtime` 绑定 `127.0.0.1:18095`，`hope-worker` `WORKER_INTERVAL_SECS=2` 同库运行，日志 `logs/reverify-hope-api.log`、`logs/reverify-hope-worker.log`；合成夹具 `fixtures.sql` 固定 UUID，经真实 API 完成 73 项接口与 26 个场景调用，全部证据在 `/home/trae/b5-s2-qa-evidence/`（`logs/reverify-*.log`、`probes/probe.py`、`probes/probe_supp.py`）。
- **门禁日志**：`logs/reverify-docs.log`、`logs/reverify-sha.log`、`logs/reverify-rust-build.log`、`logs/reverify-rust-test.log`、`logs/reverify-node-gates.log`、`logs/reverify-mig-rollback.log`。

### 26.3 首验阻断项关闭复核（B-1～B-4）

- **B-1 行范围（`055/058/041/021/049/053/054`；首验 8 条断言全部关闭并加严为 12 条 GATE-08 断言）**：
  - `021`：`kb_editor`（非空间 owner）PATCH 他人空间 `space_COND` 返回 **404 `11_021_HIDDEN`** 且 `kb_space.name` 未改；
  - `055/058`：`kb_editor` 读他人私有空间 `055` 返回 **404 `11_055_HIDDEN`**，读他人私有修订 `058` 返回 **404 `11_058_HIDDEN`**；
  - `041`：`kb_editor` 空间列表只含授权范围（实测排除私有 `PRIV`、创建者 `CRE`、范围 `SCOPE`、客户 `CUS`、受限 `RES/RES2`），同时包含内部空间 `INT`（双向断言）；
  - 显式 deny 优先：`kbdeny` 具备 `kb_admin` 角色、`S_RES` 角色 allow 策略且被账户 deny 命中——`058` 读受限修订 **404 `11_058_HIDDEN`**、`055` 读受限空间 **404 `11_055_HIDDEN`**、`041` 列表排除 `S_RES` 且含 `INT`、`021` 改受限空间被拒 **404 `11_021_HIDDEN`** 且名称未改；
  - `049/063`：`kb_reviewer` 列表仅 `owner_id=本人`（他人 0 条），读他人分派复核详情 **404 `11_063_HIDDEN`**；
  - `053/054`：`kb_maintainer` 使用记录仅本人/所管空间（他人 0 条），`kb_editor` 反馈列表仅本人/所管空间（他人空间 0 条）。
- **B-2 互链脱敏（`051/065`）**：`kbdeny` 读取含无权目标 `E_secret` 的修订链接列表，目标链接 **`target_title=null`、`target_available=false`** 且响应全文无「私有资料」；可读目标 `E_vis` 仍返回标题「可见目标条目」且 `target_available=true`；`065` 源可读目标无权返回 **200 且 `target_title=null`/`target_available=false`**；在 `S_RES` 新建含互链的已核准修订后，`kbdeny` 读该链接 `065` 返回 **404 `11_065_HIDDEN`**（含目标标题零泄露），`051` 源修订列表返回 200 空列表；不存在链接 UUID 与无权限源同为 **404 `11_065_HIDDEN`** 反枚举一致；目标归档后 `target_available=false` 且 `target_title=null`。
- **B-3 `011` 办结版本门槛**：关联草稿（draft）修订办结返回 **422 `11_011_REVISION_NOT_APPROVED`** 且 `state=processing`、`reply` 空、`row_version` 不变；送审进入 `reviewing` 后再次办结仍 **422 `11_011_REVISION_NOT_APPROVED`** 且保持 `processing`/版本不变；经 `029` 独立审核为 `approved` 后同一修订办结 **200** 转 `closed`、`resolved_revision_id` 落库且 `row_version` 仅 +1；已核准 `int_r1` 办结 200、合并环 422 `11_011_MERGE_LOOP`。
- **B-4 CI 终态**：见 §26.1 第 5 项，最新 run `52129741199` **success / completed**，4 个 job 全部 success；`cd4ed4b` 的 run 因证据提交被取消，已在 §26.1 说明代码树一致。

### 26.4 03 观察项处置复核

1. **分块解析后 `pending`、`031` 核实才 `ready`（成立）**：`Worker` 将附件解析为 `parsed` 后 `kb_chunk.index_state` 实测为 `pending`（分块数 >0，未核实前 `018` 检索零召回）；`031` 核实通过后同一 `attachment_id` 分块变为 `ready`。`crates/knowledge/src/worker.rs` 已删除解析即置 ready 逻辑，改由 `crates/knowledge/src/service.rs` `action_attachment` 在核实事务内 `pending->ready`。
2. **`070` 取 blob 实际长度（成立）**：将 `sys_file.byte_size` 改为实际 blob 长度 +100 后调用 `070`，响应 **200**、`Content-Length` 等于 blob 实际字节数（63）且正文完整，无 500/panic/断流；随后恢复元数据。`apps/api/src/handlers/knowledge.rs` 已改为 `att.content.len()` 设置 `CONTENT_LENGTH`。
3. **`036` `result` 保留 reason（理由成立）**：正式 [docs/PRODUCT.md](PRODUCT.md) §12 UI-11-04 明确「`API-11-036` 下架：`reason` 必填，后端落 `result` 并联动撤销发布」。实测 `036` 返回 200，`kb_review.state=removed`、`result='内容过时下架'`（与提交 reason 一致）、`completed_at` 非空，并联动撤回该修订全部 active 发布与公开检索 0 召回；探针已由「result 非空」加严为精确等于 reason 文本。
4. **模块 10 `assignee_spec=NULL` 不再 500（成立）**：SQL 将 `wf_node` 的 start/approve 节点 `assignee_spec` 置 NULL，模板绑定空间 `008` 送审返回 **200 `state=reviewing` 且生成 `approval_id`**（不再 `INTERNAL` 500），随后 `028/029` 仍返回 `409 11_028/029_GUARD`；补充探针 **12/12** 通过。`crates/workflow/src/service.rs` 对 `wf_node.assignee_spec` 改按 `Option<Value>` 解码并兜底 `{}`，新建节点 null 强制 `{}`。

### 26.5 遗留观察、未测项、CI 与状态

- **遗留观察项（非阻断）**：
  1. 平台级 `record_rejection` 对匿名公开请求的拒绝审计在 `014` 盗用员工 `usage_id` 场景日志出现 1 次 `ERROR failed to write denied audit event ... sys_audit_account_id_fkey`（首验同现，非本轮返修新增）；业务响应正确为 **422 `11_014_USAGE_SCOPE`**、无状态变更与数据泄露，建议平台审计后续处理匿名主体落审计的账户外键问题。
  2. `UI-11-09`（`kb_embedding/pgvector`）按范围外不注册路由/菜单、不调用 `039/071`：静态核对 `apps/admin-web/src/router/knowledgeRoutes.ts`、`knowledgeCatalog.ts`、`apiKnowledge.ts` 无路由无入口，`knowledgeRoutes.spec.ts` 中 404 通配与菜单不包含断言随 55 文件 541 用例通过；未单独运行浏览器 E2E（04 截图仅作参考，不作为放行依据）。
  3. 未测项：未做性能压测（`B5-BLK-04` 未批）；`B5-BLK-02` 附件上传/绑定链路按批准口径继续禁用，公开/门户下载与 `binding_id:null` 已实测；未对 73 项 API × 全部角色/筛选穷举（重点行范围、互链、审核双轨、撤权清索引、幂等并发、导入/复核主链路已覆盖）。
- **CI**：最新 run `52129741199`（`https://github.com/hoozhongyuan-stack/hope_rust_traeteam_1220/actions/runs/52129741199`）终态 **success / completed**，`headSha=826173c9731ff777b075414aeb249780a46af516`、`headBranch=b5/frontend-s2`，4 个 job 全部 success；`cd4ed4b` run `52129610724` 为 `cancelled`（被仅增证据的 `826173c` 取代），代码树无差异。
- **状态**：按指令新增本节并只修改 `docs/PROGRESS.md` B5-S2 后端与前端两行状态为「已验收」（未动其他行）；本轮未修改被测实现、未合并 main、未打 tag、未部署。复验证据归档 `/home/trae/b5-s2-qa-evidence/`（首验与复验探针、结果 JSON、`logs/reverify-*.log`）。

## 27 B5 S3 模块 12 AI Agent 前后端独立验收（首验/复验阻断已关闭；2026-12-28 最终复核通过）

- **验收对象**：`b5/frontend-s3` 提交 `70b23e884a24a07f245f900b265a25dcc9f90a79`（含普通合并的 `b5/backend-s3` 提交 `32843166b0a50188d6f6f0d12f0b59d5519c71b9`；相对合并前 `ae46de3`，`apps/admin-web`、`apps/web` 与锁文件/workspace 配置零改动，`migrations/`、`scripts/db/` 零改动）。范围 `docs/PRODUCT.md` §12 模块 12（AI Agent，`REQ-12`、`CT-13`、`CT-14`、`B5-GATE-08`）与 `docs/TECH.md` §21.11；13 份 V1.0 正式需求 `SHA256SUMS.txt` 13/13 通过。
- **验收人/日期**：05 独立质量与安全，2026-12-28（北京时间）。
- **轮次背景**：首验 `7b70bcf`（后端 `8b764c1`）判不通过并列出 12 项阻断；复验 `ae46de3`（后端 `86fdeae`）逐项确认 12 项阻断关闭、无新阻断，仅残留 **B-R2-01**（私密 AI 接口 `no-store` 覆盖不全：公开 `014/015/016/017/029`、员工 `023/024/025/026` 与 `/staff/records/ai-*` 部分响应缺失）；本轮针对 `70b23e8` 只复核 B-R2-01 与范围外副作用/核心回归，不修改被测实现。

### 27.1 结论

**通过，B-R2-01 已关闭，0 残留阻断；B5-S3 后端与前端两行可转「已验收」。** 同一独立环境独立黑盒探针 **57 项断言全部通过（57 PASS / 0 FAIL）**：

1. **整改定位与范围**：`ae46de3..70b23e8` 仅 5 个文件变更（`apps/api/src/middleware.rs`、`apps/api/src/handlers/ai.rs`、`apps/api/tests/b5_s3_ai_integration.rs`、`docs/TECH.md`、`docs/PROGRESS.md`），无迁移、无脚本、无前端变更。`middleware.rs` 新增 `is_private_no_store_path` / `apply_private_no_store`，对 `/api/v1/portal/`、`/api/v1/public/knowledge/`、`/api/v1/public/ai/`、`/api/v1/staff/ai/`、`/api/v1/staff/me/ai/`、`/api/v1/staff/records/ai-`、`/api/v1/staff/actions/ai-`、`/api/v1/staff/definitions/ai-` 统一追加 `Cache-Control: no-store`（并保留 `Pragma: no-cache`），在 `request_context` 对 2xx/4xx/5xx 及 CSRF 403 响应后置生效；`handlers/ai.rs` 删除零散 `with_no_store`。
2. **公开接口 7 项 × 成功/4xx = 14/14**：`013`（200 + 422 `12_013_AGENT_OFFLINE`）、`014`（200 + 409 `12_014_CHAT_ENDED`）、`015`（200 + 400 `12_015_CURSOR`）、`016`（200 + 422 `12_016_ANSWER_INVALID`）、`017`（200 含 `handoff_id` + 422 `12_017_CHAT_SCOPE`）、`027`（200 SSE + 400 `12_027_STREAM`）、`030`（200 + 401 `12_030_SESSION`）全部带 `Cache-Control: no-store`。
3. **门户接口 7 项 × 成功/4xx = 14/14**：`012`（200 且 `ticket_no` 存在 + 409 `12_012_TICKET_CONFIRM`）、`018`（200 + 422 `12_018_AGENT_OFFLINE`）、`019`（200 + 409 `12_019_CHAT_ENDED`）、`020`（200 + 400 `12_020_CURSOR`）、`021`（200 + 422 `12_021_ANSWER_INVALID`）、`028`（200 + 400 `12_028_STREAM`）、`031`（200 + 跨客户 401 `12_031_SESSION`）全部带 `Cache-Control: no-store`。
4. **员工接口 8 项 × 成功/4xx = 16/16**：`023`（200 + 422 `12_023_AGENT_OFFLINE`）、`024`（200 + 409 `12_024_CHAT_ENDED`）、`025`（200 + 400 `12_025_CURSOR`）、`026`（200 + 422 `12_026_ANSWER_INVALID`）、`029`（200 + 400 `12_029_STREAM`）、`032`（200 + 401 `12_032_SESSION`）、`010`（200 + 412 `STALE_VERSION`）、`048`（200 + 422 `12_048_STATE`）全部带 `Cache-Control: no-store`。
5. **记录接口 5 类 = 12/12**：`/staff/records/ai-message|ai-citation|ai-feedback|ai-operation|ai-agent` 列表成功均 200 且带 `no-store`；`ai-message`、`ai-agent` 详情成功 200 且带 `no-store`；五类不存在/无权详情均 404 `12_059/061/067/062/050_HIDDEN` 且带 `no-store`。
6. **核心回归 1/1**：`089` egress 撤销 `POST /api/v1/staff/actions/ai-egress/{id}/sm1206-1-a04` 返回 200、`data.action_code="sm1206-1-a04"` 且 `Cache-Control: no-store`；`030` 无/错访客仍为 401 `12_030_SESSION`、`031` 跨客户 401、`017` 人工交接返回 `handoff_id`、`012` 建单返回 `ticket_no`，未见范围外副作用。

### 27.2 独立环境、门禁与证据

- **环境**：Rust stable `rustc 1.100.1 (20ddd0171 2026-11-25)` / cargo 1.100.1（`RUSTUP_TOOLCHAIN=stable`，链接器 `/home/trae/cc`）；Node `v24.24.0`、pnpm `10.12.4`；PostgreSQL 18（`/home/trae/pg/usr/lib/postgresql/18/bin`，本轮新建隔离集群 `/tmp/qa-b5s3-r3` `127.0.0.1:55497`，库 `qa_r3`，角色 `hope_migrator` / `hope_runtime` 分离）。
- **服务与夹具**：当前树编译的 `target/debug/hope-api` 以运行账号 `hope_runtime` 启动于 `127.0.0.1:18099`；独立 Python 黑盒探针 `probe_nostore.py`（HTTP/JSON + psql 断言，不依赖 04 自测）逐条验证上述成功、4xx 状态码、错误码与 `Cache-Control`，结果 `57 PASS / 0 FAIL`。
- **本地门禁（本轮重跑）**：`python3 scripts/ci/check_docs.py` 通过；`docs/requirements` `sha256sum -c SHA256SUMS.txt` 13/13 通过；`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo build --workspace --all-targets` 均 `rc=0`；`cargo test --workspace` **40 个测试结果汇总 148 项通过、0 失败、0 忽略**（含 `b5_s3_ai_integration` 8 项、`clippy`/`build` 日志见归档）；隔离 PG18 空库连续两次 `hope-migrate migrate` 幂等（`_sqlx_migrations=28`、19 张 `ai_*` 表），`hope-migrate check-separation` 输出 `account separation ok`。
- **远端 CI**：GitHub Actions run `52193615179` 终态 **success**，`headSha=70b23e884a24a07f245f900b265a25dcc9f90a79`、`headBranch=b5/frontend-s3`（委托方提供并结合本地门禁复核）。
- **证据归档**：`/home/trae/b5-s3-final-evidence/`（`probe_nostore.py`、`results.json`、`probe-run.log`、`setup_probe.sh`、`docs-gate.log`、`sha-gate.log`、`fmt.log`、`qa-r3-clippy.log`、`qa-r3-build.log`、`qa-r3-test.log`）。

### 27.3 遗留观察项与非阻断边界

- **OBS-27-01（非阻断，平台拒绝审计外键）**：拒绝路径偶发服务端日志 `ERROR failed to write denied audit event ... sys_audit_account_id_fkey`（首验、复验与本轮均观察到同源记录）；不影响拒绝响应状态码、错误码、`no-store` 头或数据隔离，建议平台审计后续处理匿名/无权主体落审计的账户外键问题。
- **已知边界（非本轮新出，不阻断）**：真实商业模型外发/计费与评测集量化质量判定按 `B5-BLK-03/05`（TECH §21.11）仍阻断未测；附件上传按 `TBD-100` 保持禁用；`TBD-108` 双轨映射未批。本轮仅按指令复核 B-R2-01 与核心回归，未重跑全量 93 API/14 组状态机 58 边深探针（前两轮已覆盖并关闭 12 项阻断）。
- **状态**：按指令新增本节并把 `docs/PROGRESS.md` B5-S3 后端与前端两行转为「已验收」（未动其他行）；本轮未修改被测实现、未合并 main、未打 tag、未部署。
