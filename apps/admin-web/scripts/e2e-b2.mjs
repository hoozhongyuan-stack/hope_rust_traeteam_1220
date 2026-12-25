#!/usr/bin/env node
/**
 * B2 PC 后台（模块 01 27 页 / 模块 02 13 页 / 模块 13 CRM 待办子集）真实后端隔离库联调脚本。
 *
 * 前置：
 *  1) 已启动隔离 PostgreSQL 18 并迁移/初始化管理员（默认 hope_b2_ui@127.0.0.1:55433）；
 *  2) 已启动 hope-api（默认 127.0.0.1:18082，连接 hope_runtime）；
 *  3) 已启动 admin-web Vite（默认 127.0.0.1:15173，VITE_API_PROXY_TARGET=http://127.0.0.1:18082）。
 *
 * 运行：
 *  node apps/admin-web/scripts/e2e-b2.mjs
 *
 * 说明：
 *  - 仅对后端未提供 HTTP 写入口的静态外键/成员绑定/测试身份/失效指针使用 SQL 夹具，逐项写入报告 fixtures；
 *  - 业务对象建档、流转、分配、跟进、转化、商机、报价、投递、公开表单、原单核实、复核裁定均走真实后端与浏览器 UI；
 *  - 结果 JSON 与截图写入工作区 artifacts/b2-admin/（不写入 05 专属 docs/quality/）。
 */
import fs from 'node:fs'
import path from 'node:path'
import { ENV, uiLogin, createReportRunner, loadChromium, REPO_ROOT, OUT_DIR, SHOT_DIR, SHARED_EVIDENCE_DIR, resetSharedScreenshots, syncEvidenceToShared } from './e2e-b2-helpers.mjs'

const chromium = await loadChromium()
resetSharedScreenshots()
process.on('exit', () => {
  syncEvidenceToShared()
})
import { runCmsScenarios } from './e2e-b2-cms.mjs'
import { setupCrmActors, runCrmScenarios } from './e2e-b2-crm.mjs'
import { runVerifyScenarios } from './e2e-b2-verify.mjs'
import { runP2Scenarios } from './e2e-b2-p2.mjs'
import { runPermissionAndIfMatchScenario } from './e2e-b2-perm.mjs'

const outJson = path.join(OUT_DIR, 'e2e-results.json')
fs.mkdirSync(SHOT_DIR, { recursive: true })

const { execFileSync } = await import('node:child_process')
let gitHead = ''
try {
  gitHead = execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim()
} catch {
  gitHead = ''
}

const report = {
  gitCommit: gitHead,
  batch: 'B2 PC 后台真实后端隔离库联调',
  branch: process.env.GIT_BRANCH || 'b2/admin',
  startedAt: new Date().toISOString(),
  environment: {
    uiBase: ENV.uiBase,
    apiBase: ENV.apiBase,
    pgDb: ENV.pgDb,
    pgPort: ENV.pgPort,
    chromeBin: ENV.chromeBin || 'playwright-bundled-default',
    note: '真实 hope-api 进程 + 隔离 PostgreSQL 18.7 数据库（hope_runtime 运行账号连接） + 真实 Chrome 浏览器 UI 与 HTTP',
  },
  scenarios: [],
  summary: { total: 0, passed: 0, failed: 0, backendDefectsFound: 0 },
  fixtures: [],
  backendDefects: [],
}

const runScenario = createReportRunner(report, outJson)
const browser = await chromium.launch({
  headless: true,
  executablePath: ENV.chromeBin || undefined,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
})
globalThis.__b2Browser = browser

try {
  // 先准备测试角色/组织汇报关系/显式最小权限夹具（迁移 0010 后 org_admin 默认无 CRM 权限，admin 显式绑 sales_manager 并设为测试员工上级）
  const setupAdmin = await uiLogin(browser, { login: ENV.adminLogin, password: ENV.adminPassword })
  const state = {}
  const fixtures = []
  const actors = await setupCrmActors(browser, setupAdmin.context, state, fixtures)
  await setupAdmin.context.close()
  // 夹具就绪后重新登录管理员，保证前端 me.permissions 与最新授权一致（不因旧快照造成误禁用）
  const admin = await uiLogin(browser, { login: ENV.adminLogin, password: ENV.adminPassword })
  await runCmsScenarios({ runScenario, adminPage: admin.page, adminContext: admin.context, browser, state, fixtures })
  await runCrmScenarios({ runScenario, state, actors, adminContext: admin.context, browser, fixtures })
  await runVerifyScenarios({ runScenario, adminContext: admin.context, adminPage: admin.page, state, fixtures })
  await runP2Scenarios({ runScenario, adminContext: admin.context, adminPage: admin.page, browser, state, fixtures })
  await runPermissionAndIfMatchScenario({ runScenario, adminContext: admin.context, adminPage: admin.page, browser, state, fixtures })
  report.fixtures = fixtures
  report.summaryNote = '合并后端 612e24a（含 484013b 与 328fef7、迁移 0010）后重跑：原流程/阶段 SQL 夹具已改为真实 HTTP 创建并启用；剩余 SQL 夹具仅用于未挂载 HTTP 写入口的测试身份凭据、模块09顺延的客户成员绑定、域名 DNS 核验状态 Worker 顺延、cms_prompt 新建未挂载行、cms_seo_issue 确定性行与跨归属失权待办指针，均已逐项登记于 fixtures；所有放开业务写接口均经真实 HTTP/Chrome UI 执行。'
  report.finishedAt = new Date().toISOString()
  fs.writeFileSync(outJson, JSON.stringify(report, null, 2))
  console.log(`\nFINAL SUMMARY: scenarios=${report.summary.total} passed=${report.summary.passed} failed=${report.summary.failed}; backendDefectsFound=${report.backendDefects.length}`)
  syncEvidenceToShared()
  console.log(`RESULT_JSON=${outJson}`)
  console.log(`SHARED_EVIDENCE_DIR=${SHARED_EVIDENCE_DIR}`)
  if (report.summary.failed > 0) process.exitCode = 1
} finally {
  await browser.close()
}
