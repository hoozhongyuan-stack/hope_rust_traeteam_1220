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
import { chromium } from '/home/trae/.npm/_npx/0b9ff77863cb6e9f/node_modules/@playwright/test/node_modules/playwright-core/index.mjs'
import { ENV, uiLogin, createReportRunner, OUT_DIR, SHOT_DIR } from './e2e-b2-helpers.mjs'
import { runCmsScenarios } from './e2e-b2-cms.mjs'
import { setupCrmActors, runCrmScenarios } from './e2e-b2-crm.mjs'
import { runVerifyScenarios } from './e2e-b2-verify.mjs'

const outJson = path.join(OUT_DIR, 'e2e-results.json')
fs.mkdirSync(SHOT_DIR, { recursive: true })

const report = {
  batch: 'B2 PC 后台真实后端隔离库联调',
  branch: process.env.GIT_BRANCH || 'b2/admin',
  startedAt: new Date().toISOString(),
  environment: {
    uiBase: ENV.uiBase,
    apiBase: ENV.apiBase,
    pgDb: ENV.pgDb,
    pgPort: ENV.pgPort,
    chromeBin: ENV.chromeBin,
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
  executablePath: ENV.chromeBin,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
})
globalThis.__b2Browser = browser

try {
  const admin = await uiLogin(browser, { login: ENV.adminLogin, password: ENV.adminPassword })
  const state = {}
  const fixtures = []
  await runCmsScenarios({ runScenario, adminPage: admin.page, adminContext: admin.context, browser, state, fixtures })
  const actors = await setupCrmActors(browser, admin.context, state, fixtures)
  await runCrmScenarios({ runScenario, state, actors, adminContext: admin.context, browser, fixtures })
  await runVerifyScenarios({ runScenario, adminContext: admin.context, adminPage: admin.page, state, fixtures })
  report.fixtures = fixtures
  report.summaryNote = 'SQL 夹具仅用于后端未提供 HTTP 写入口的测试身份凭据/静态流程外键/客户成员绑定/失权待办指针，均已逐项注明；业务对象与业务流转均走真实后端 API 与真实 Chrome UI。'
  report.finishedAt = new Date().toISOString()
  fs.writeFileSync(outJson, JSON.stringify(report, null, 2))
  console.log(`\nFINAL SUMMARY: scenarios=${report.summary.total} passed=${report.summary.passed} failed=${report.summary.failed}; backendDefectsFound=${report.backendDefects.length}`)
  console.log(`RESULT_JSON=${outJson}`)
  if (report.summary.failed > 0) process.exitCode = 1
} finally {
  await browser.close()
}
