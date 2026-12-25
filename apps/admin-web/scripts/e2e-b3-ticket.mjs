#!/usr/bin/env node
/**
 * B3 S3 模块 05 工单管理 真实隔离 PostgreSQL 18 + hope-api + hope-worker + 生产构建 + 真实 Chrome E2E 入口。
 * 用法：node apps/admin-web/scripts/e2e-b3-ticket.mjs
 * 环境变量覆盖：B3T_UI_BASE / B3T_WEB_BASE / B3T_API_BASE / B3T_PG_* / B3T_EVIDENCE_DIR / B3T_PLAYWRIGHT_CORE / B3T_CHROME_BIN / B3T_REPO_ROOT。
 * 脚本不硬编码工作区路径；证据写入 EVIDENCE_DIR（默认 ~/b3-ticket-frontend-evidence）。
 */
import { execFileSync } from 'node:child_process'
import path from 'node:path'
import { writeFileSync } from 'node:fs'
import {
  ENV,
  REPO_ROOT,
  EVIDENCE_DIR,
  OUT_JSON,
  loadChromium,
  createReportRunner,
  sql,
} from './e2e-b3-ticket-helpers.mjs'
import { ensureBaseFixtures, bindDrivers } from './e2e-b3-ticket-fixtures.mjs'
import { registerStaffScenariosA } from './e2e-b3-ticket-staff-a.mjs'
import { registerStaffScenariosB } from './e2e-b3-ticket-staff-b.mjs'
import { registerStaffScenariosC } from './e2e-b3-ticket-staff-c.mjs'
import { registerPortalScenariosA } from './e2e-b3-ticket-portal-a.mjs'
import { registerPortalScenariosB } from './e2e-b3-ticket-portal-b.mjs'

function gitInfo() {
  try {
    const commit = execFileSync('git', ['-C', REPO_ROOT, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim()
    const branch = execFileSync('git', ['-C', REPO_ROOT, 'branch', '--show-current'], { encoding: 'utf8' }).trim()
    const porcelain = execFileSync('git', ['-C', REPO_ROOT, 'status', '--porcelain'], { encoding: 'utf8' }).trim()
    return { gitCommit: commit, gitBranch: branch, gitDirty: porcelain.length > 0, dirtyEntries: porcelain ? porcelain.split('\n') : [] }
  } catch (err) {
    return { gitCommit: 'unknown', gitBranch: 'unknown', gitDirty: true, gitError: String(err) }
  }
}

const PAGE_INVENTORY = [
  { formalUi: 'UI-05-04', dispatchLabel: '员工 9 页之 1（UI-05-04）', route: '/service/tickets', title: '服务受理台' },
  { formalUi: 'UI-05-05', dispatchLabel: '员工 9 页之 2（UI-05-05）', route: '/service/eligibility', title: '权益核实与商务确认' },
  { formalUi: 'UI-05-06', dispatchLabel: '员工 9 页之 3（UI-05-06）', route: '/service/dispatch', title: '工单分派与接单' },
  { formalUi: 'UI-05-07', dispatchLabel: '员工 9 页之 4（UI-05-07）', route: '/service/processing', title: '处理与解决方案' },
  { formalUi: 'UI-05-08', dispatchLabel: '员工 9 页之 5（UI-05-08）', route: '/service/sla', title: '服务时限监控（SLA）' },
  { formalUi: 'UI-05-09', dispatchLabel: '员工 9 页之 6（UI-05-09）', route: '/service/roster', title: '服务团队与排班' },
  { formalUi: 'UI-05-10', dispatchLabel: '员工 9 页之 7（UI-05-10）', route: '/service/templates', title: '工单分类与模板' },
  { formalUi: 'UI-05-11', dispatchLabel: '员工 9 页之 8（UI-05-11）', route: '/service/incidents', title: '故障事件与时间线' },
  { formalUi: 'UI-05-12', dispatchLabel: '员工 9 页之 9（UI-05-12）', route: '/service/reviews', title: '服务评价复盘' },
  { formalUi: 'UI-05-01', dispatchLabel: '客户中心门户 3 页之「进度查看/我的工单入口」（派工统称门户 UI-05-01～03，正式清单门户列表为 UI-05-01）', route: '/portal/tickets', title: '我的工单（客户门户）' },
  { formalUi: 'UI-05-02', dispatchLabel: '客户中心门户 3 页之「提交工单」（派工统称门户 UI-05-01～03，正式编号 UI-05-02）', route: '/portal/tickets/new', title: '提交报障（客户门户）' },
  { formalUi: 'UI-05-03', dispatchLabel: '客户中心门户 3 页之「进度查看 / 评价与重开」（正式编号 UI-05-03）', route: '/portal/tickets/:id', title: '工单进度与方案确认（客户门户）' },
]

async function main() {
  const gitAtStart = gitInfo()
  const chromium = await loadChromium()
  const browser = await chromium.launch({
    executablePath: ENV.chromeBin,
    headless: process.env.B3T_HEADED !== '1',
    args: ['--no-sandbox', '--disable-dev-shm-usage'],
  })
  const pgVersion = sql('SHOW server_version')
  const startedAt = new Date().toISOString()

  const report = {
    suite: 'B3 S3 模块05工单管理 前端真实联调 E2E（员工 9 页 + 客户门户 3 页）',
    startedAt,
    finishedAt: null,
    gitCommit: gitAtStart.gitCommit,
    gitDirty: gitAtStart.gitDirty,
    git: gitAtStart,
    gitAtEnd: null,
    environment: {
      uiBase: ENV.uiBase,
      webBase: ENV.webBase,
      apiBase: ENV.apiBase,
      pgVersion,
      chromeVersion: browser.version(),
      backend: '真实编译 target/debug/hope-api + 独立 hope-worker（间隔 2s）',
      builds: 'admin-web vite build 生产包（vite preview 代理 /api）+ apps/web Nuxt .output 生产 SSR/BFF 服务',
    },
    pageNumberingNote:
      '正式交互稿页面编号：员工 9 页为 UI-05-04～UI-05-12；客户门户 3 页正式编号为 UI-05-01（我的工单/列表）、UI-05-02（提交报障）、UI-05-03（进度查看/方案确认/评价/重开）。派工描述中的「员工 UI-05-01～09 / 门户 UI-05-01～03」为按模块内顺序的简称，本报告同时给出正式编号与对应关系，12 个页面全部实测。',
    pageInventory: PAGE_INVENTORY.map((p) => ({ ...p, coveredByScenarios: [], passed: false })),
    summary: {
      total: 0,
      passed: 0,
      failed: 0,
      assertions: { total: 0, passed: 0, failed: 0 },
      pagesCovered: [],
    },
    scenarios: [],
  }

  const persistFinal = () => {
    const endGit = gitInfo()
    report.gitAtEnd = endGit
    report.gitCommit = endGit.gitCommit
    report.gitDirty = endGit.gitDirty
    report.finishedAt = new Date().toISOString()
    for (const item of report.pageInventory) {
      const matched = report.scenarios.filter((s) => (s.uiCodes || []).includes(item.formalUi))
      item.coveredByScenarios = matched.map((s) => `${s.id}(${s.passed ? 'PASS' : 'FAIL'})`)
      item.passed = matched.length > 0 && matched.some((s) => s.passed) && !matched.some((s) => !s.passed)
    }
    report.summary.pagesPassed = report.pageInventory.filter((p) => p.passed).length
    report.summary.all12PagesPassed = report.pageInventory.every((p) => p.passed)
    writeFileSync(OUT_JSON, JSON.stringify(report, null, 2))
  }

  const { runScenario } = createReportRunner(report)

  try {
    console.log(`[E2E] 初始化隔离夹具（PG ${pgVersion}，提交 ${gitAtStart.gitCommit}，dirty=${gitAtStart.gitDirty}）...`)
    const F = await ensureBaseFixtures(browser)
    F.browser = browser
    F.startGit = gitAtStart
    writeFileSync(path.join(EVIDENCE_DIR, 'fixtures-context.json'), JSON.stringify({
      runTag: F.runTag,
      sites: F.sites,
      groups: F.defs.g1,
      categories: [F.defs.catBug.code, F.defs.catComplaint.code],
      contracts: Object.fromEntries(Object.entries(F.contracts).map(([k, v]) => [k, v.contractId])),
    }, null, 2))
    const D = bindDrivers(F)

    // 执行顺序注意：先跑 UI-05-12（会创建 3 条 svc_rating）之前/之后互不影响；UI-05-05 独占本 run 的 cQ1 合同。
    await registerStaffScenariosA(runScenario, F, D)
    await registerStaffScenariosB(runScenario, F, D)
    await registerStaffScenariosC(runScenario, F, D)
    await registerPortalScenariosA(runScenario, F, D)
    await registerPortalScenariosB(runScenario, F, D)
  } catch (fatal) {
    report.fatalError = fatal?.stack || String(fatal)
    console.error('[E2E] 致命异常：', fatal)
  } finally {
    persistFinal()
    await browser.close().catch(() => {})
  }

  console.log(`\n[E2E 汇总] 场景 ${report.summary.passed}/${report.summary.total} 通过；断言 ${report.summary.assertions.passed}/${report.summary.assertions.total} 通过；12 页通过数 ${report.summary.pagesPassed ?? 0}/12；gitCommit=${report.gitCommit} gitDirty=${report.gitDirty}`)
  console.log(`[E2E] 结果文件：${OUT_JSON}`)
  const ok = report.summary.failed === 0 && report.summary.total > 0 && report.summary.all12PagesPassed && report.summary.assertions.failed === 0 && !report.fatalError
  process.exitCode = ok ? 0 : 1
}

main().catch((err) => {
  console.error(err)
  process.exit(2)
})
