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
