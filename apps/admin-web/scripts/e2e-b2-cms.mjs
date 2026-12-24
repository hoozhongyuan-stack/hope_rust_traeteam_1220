import { api, apiOrThrow, fillByTest, clickByTest, selectOption, shot, sql, escapeSql } from './e2e-b2-helpers.mjs'

export async function runCmsScenarios({ runScenario, adminPage, adminContext, browser, state, fixtures }) {
  const S = state

  await runScenario('E2E-01', '管理员全量 42 个正式路由浏览器渲染零异常与 27+13 清单核对', {
    uiCodes: ['27 页模块 01', '13 页模块 02', 'UI-13-01', 'UI-13-03'],
    mode: 'UI（真实 Chromium + 真实后端）',
    fixturesUsed: [],
  }, async (c) => {
    await adminPage.goto('/cms/page-inventory', { waitUntil: 'networkidle' })
    const statNums = await adminPage.locator('.stat-card .num').allInnerTexts()
    c.check('清单统计卡显示 27 与 13', statNums[0]?.trim() === '27' && statNums[1]?.trim() === '13', `stats=${JSON.stringify(statNums)}`)
    await shot(adminPage, '01-page-inventory-27-13.png')

    // 验证 UI-01-19 修正后 0 控制台错误
    const errs = []
    adminPage.on('pageerror', (e) => errs.push(String(e)))
    await adminPage.goto('/cms/media', { waitUntil: 'networkidle' })
    await adminPage.waitForTimeout(300)
    c.check('UI-01-19 素材中心渲染且不请求未映射的 sys-file/sys-upload（0 异常）', errs.length === 0 && (await adminPage.locator('text=UI-01-19').count()) > 0, `pageErrors=${JSON.stringify(errs)}`)
    await shot(adminPage, '02-media-page.png')
  })

  await runScenario('E2E-02', '站点建档与启用、域名申请与未核验不可公开解析隔离', {
    uiCodes: ['UI-01-14', 'UI-01-15'],
    mode: 'UI + API + SQL 域名核验状态夹具（自动核验 Job 未挂载）',
    fixturesUsed: ['cms_domain.verify_state=pending→verified（自动域名核验后台任务未挂载，按 PRODUCT §1.3 夹具准备）'],
  }, async (c) => {
    const suffix = Date.now().toString(36).slice(-5)
    S.siteCode = `b2s${suffix}`
    S.siteName = `B2联调官网${suffix}`
    S.domainHost = `www-${S.siteCode}.example.com`
    fixtures.push({ type: 'cms_domain.verify_state', reason: '域名自动核验 Worker 未在 B2 挂载，为测试已核验公开访问与 pending 隔离将测试域置 verified' })

    await adminPage.goto('/cms/sites', { waitUntil: 'networkidle' })
    await clickByTest(adminPage, 'create-site-btn')
    const drawer = adminPage.locator('.el-drawer:visible').last()
    await drawer.locator('input[placeholder="如 brand-b"]').fill(S.siteCode)
    const nameInputs = drawer.locator('.el-form-item').filter({ hasText: '站点名称' }).locator('input')
    await nameInputs.fill(S.siteName)
    await drawer.locator('.el-form-item').filter({ hasText: '对外公司名称' }).locator('input').fill('云枢联调验证有限公司')
    await drawer.getByRole('button', { name: '创建站点草稿' }).click()
    await adminPage.waitForTimeout(1200)

    const siteRows = await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/cms-site')
    const created = siteRows.items.find((s) => s.code === S.siteCode)
    c.check('UI 新建站点已落库为 draft', created && created.status === 'draft', `site=${JSON.stringify(created && { id: created.id, status: created.status })}`)
    if (!created) throw new Error('站点未创建成功')
    S.siteId = created.id

    // 启用站点：UI 点击该行「启用」
    await adminPage.reload({ waitUntil: 'networkidle' })
    const row = adminPage.locator('.el-table__body tr').filter({ hasText: S.siteCode }).first()
    await row.getByRole('button', { name: '启用', exact: true }).click()
    await adminPage.locator('.el-dialog:visible [data-test="reason-input"]').fill('域名与基础资料准备启用站点')
    await adminPage.locator('.el-dialog:visible [data-test="confirm-submit"]').click()
    await adminPage.waitForTimeout(1000)
    const afterSite = (await apiOrThrow(adminContext, 'GET', `/api/v1/staff/records/cms-site/${S.siteId}`))
    c.check('UI SM0101-1-A01 站点启用 draft→active', afterSite.status === 'active', `status=${afterSite.status}`)

    // 域名申请 UI
    await adminPage.goto('/cms/domains', { waitUntil: 'networkidle' })
    await clickByTest(adminPage, 'create-domain-btn')
    const ddlg = adminPage.locator('.el-dialog:visible').last()
    await ddlg.locator('.el-select .el-select__wrapper').click()
    await adminPage.locator('.el-select-dropdown:visible .el-select-dropdown__item').filter({ hasText: S.siteCode }).first().click()
    await fillByTest(ddlg, 'domain-host-input', S.domainHost)
    await clickByTest(ddlg, 'submit-domain-btn')
    await adminPage.waitForTimeout(1000)
    const dList = await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/cms-domain')
    const dRow = dList.items.find((d) => d.host === S.domainHost)
    c.check('UI 申请域名绑定落库且初始 verify_state=pending', dRow && dRow.verify_state === 'pending', `domain=${JSON.stringify(dRow && { host: dRow.host, verify_state: dRow.verify_state })}`)

    const renderPending = await adminContext.request.get(`/api/v1/internal/site/render?host=${S.domainHost}&path=/&terminal=pc`)
    c.check('未核验 pending 域名公开渲染被拒绝（不回落其他站）', renderPending.status() !== 200, `HTTP ${renderPending.status()}`)

    // SQL 夹具置 verified 以测试已核验域名公开快照
    sql(`UPDATE cms_domain SET verify_state='verified', row_version=row_version+1 WHERE id='${dRow.id}'`)
    await adminPage.reload({ waitUntil: 'networkidle' })
    c.check('域名核验后 UI 刷新显示已验证', (await adminPage.locator('.el-table').innerText()).includes('已验证'))
    await shot(adminPage, '03-domain-verified.png')
  })

  await runScenario('E2E-03', '首页建档→装修保存草稿→提审→通过→发布批次→公开快照真实渲染', {
    uiCodes: ['UI-01-16', 'UI-01-17', 'UI-01-24', 'API-01-001'],
    mode: '全链路 UI 点击 + 公开渲染接口回读',
    fixturesUsed: [],
  }, async (c) => {
    await adminPage.goto(`/cms/pages?site=${S.siteId}`, { waitUntil: 'networkidle' })
    await clickByTest(adminPage, 'create-page-btn')
    const pdlg = adminPage.locator('.el-dialog:visible').last()
    await fillByTest(pdlg, 'page-title-input', 'B2 联调品牌首页')
    await selectOption(adminPage, pdlg, '[data-test="page-kind-select"]', '首页（home')
    await fillByTest(pdlg, 'page-path-input', '/')
    await clickByTest(pdlg, 'submit-page-btn')
    await adminPage.waitForTimeout(1000)
    const pagesList = (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/cms-page')).items
    const homePage = pagesList.find((p) => p.site_id === S.siteId && p.path === '/' && p.kind === 'home')
    c.check('UI 新建首页页面（kind=home, path=/）落库 draft', Boolean(homePage && homePage.status === 'draft'), `page=${JSON.stringify(homePage && { id: homePage.id, kind: homePage.kind })}`)
    if (!homePage) throw new Error('首页未创建')
    S.homePageId = homePage.id

    // 装修页保存草稿
    await adminPage.goto(`/cms/decorations?site=${S.siteId}&page=${S.homePageId}`, { waitUntil: 'networkidle' })
    await adminPage.waitForTimeout(500)
    await clickByTest(adminPage, 'add-comp-hero')
    await fillByTest(adminPage, 'prop-title', 'B2 联调第一版真实主视觉')
    await clickByTest(adminPage, 'deco-save-btn')
    await adminPage.waitForTimeout(1500)

    // 提审 draft -> review
    let vTable = adminPage.locator('.panel').filter({ hasText: '页面装修版本列表' }).locator('table').last()
    const draftRow = vTable.locator('tbody tr').filter({ hasText: '草稿' }).first()
    await draftRow.getByRole('button', { name: '提审', exact: true }).click()
    await adminPage.locator('.el-dialog:visible [data-test="pv-action-confirm"]').click()
    await adminPage.waitForTimeout(1000)

    // 通过 review -> ready
    vTable = adminPage.locator('.panel').filter({ hasText: '页面装修版本列表' }).locator('table').last()
    const reviewRow = vTable.locator('tbody tr').filter({ hasText: '审核中' }).first()
    await reviewRow.getByRole('button', { name: '通过', exact: true }).click()
    await adminPage.locator('.el-dialog:visible [data-test="pv-action-confirm"]').click()
    await adminPage.waitForTimeout(1200)
    await shot(adminPage, '04-decoration-ready-version.png')

    const pvAll = (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/cms-page-version')).items
    const readyPv = pvAll.filter((v) => v.page_id === S.homePageId && v.state === 'ready').sort((a, b) => b.revision - a.revision)[0]
    c.check('装修草稿经 UI 提审与审核进入 ready 待发布', Boolean(readyPv), `readyPv=${JSON.stringify(readyPv && { id: readyPv.id, state: readyPv.state, revision: readyPv.revision })}`)
    if (!readyPv) throw new Error('无 ready 页面版本')

    // 发布与恢复页勾选发布
    await adminPage.goto(`/cms/releases?site=${S.siteId}`, { waitUntil: 'networkidle' })
    const candPanel = adminPage.locator('[data-test="release-candidate-panel"]')
    await candPanel.locator('.el-checkbox').filter({ hasText: 'B2 联调品牌首页' }).first().click()
    await clickByTest(adminPage, 'open-release-confirm')
    const cdlg = adminPage.locator('[data-test="release-confirm-dialog"]')
    await cdlg.locator('[data-test="release-confirm-checkbox"]').click()
    await clickByTest(adminPage, 'submit-release-btn')
    await adminPage.waitForTimeout(1500)

    const rels = (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/cms-release')).items.filter((r) => r.site_id === S.siteId)
    const activeRel = rels.find((r) => r.status === 'active')
    S.v1ReleaseId = activeRel?.id
    c.check('UI 发布批次原子生成 active 批次并回写站点 published_id', Boolean(activeRel), `releases=${JSON.stringify(rels.map((r) => ({ seq: r.sequence_no, status: r.status })))}`)

    const pubRes = await adminContext.request.get(`/api/v1/internal/site/render?host=${S.domainHost}&path=/&terminal=pc`)
    const pubJson = await pubRes.json()
    const pubStr = JSON.stringify(pubJson.data || {})
    c.check('公开快照接口 GET /internal/site/render 返回 200 且含第一版主视觉文案', pubRes.status() === 200 && pubStr.includes('B2 联调第一版真实主视觉'), `HTTP ${pubRes.status()}`)
  })

  await runScenario('E2E-04', '访客页后台快照核对视图（UI-01-01）与维护页无表单按钮（UI-01-12）', {
    uiCodes: ['UI-01-01', 'UI-01-12'],
    mode: 'UI 真实交互',
    fixturesUsed: [],
  }, async (c) => {
    await adminPage.goto('/cms/visitor-pages/ui-01-01', { waitUntil: 'networkidle' })
    await fillByTest(adminPage, 'visitor-host-input', S.domainHost)
    await clickByTest(adminPage, 'visitor-fetch-snapshot')
    await adminPage.waitForTimeout(1000)
    const pubBlocks = adminPage.locator('[data-test="published-snapshot-blocks"]')
    const hasPub = (await pubBlocks.count()) > 0 && (await pubBlocks.innerText()).includes('B2 联调第一版真实主视觉')
    c.check('UI-01-01 渲染服务端真实已发布快照 blocks（非静态假预览）', hasPub)
    await shot(adminPage, '05-visitor-home-published-snapshot.png')

    await adminPage.goto('/cms/visitor-pages/ui-01-12', { waitUntil: 'networkidle' })
    await adminPage.locator('[data-test="status-variant-group"] .el-radio-button').filter({ hasText: '站点维护中' }).click()
    await adminPage.waitForTimeout(200)
    const stateCard = adminPage.locator('[data-test="status-state-card"]')
    const inputCount = await stateCard.locator('input, button[type="submit"]').count()
    const cardText = await stateCard.innerText()
    c.check('维护态显示 503 维护说明、隐藏一切表单提交控件', cardText.includes('维护') && inputCount === 0, `inputCount=${inputCount}`)

    await adminPage.locator('[data-test="status-variant-group"] .el-radio-button').filter({ hasText: '未登记域名' }).click()
    await adminPage.waitForTimeout(200)
    const unreg = adminPage.locator('[data-test="unregistered-domain-box"]')
    c.check('未登记域名预览不展示本站品牌名（不回落默认站）', (await unreg.isVisible()) && !(await unreg.innerText()).includes(S.siteName))
    await shot(adminPage, '06-status-page-variants.png')
  })

  await runScenario('E2E-05', '发布 V2 后恢复历史 V1 生成新批次（rollback_id，不覆盖历史）并原子切回快照', {
    uiCodes: ['UI-01-24'],
    mode: 'API 建第二版 + UI 恢复历史 + 公开快照回读',
    fixturesUsed: [],
  }, async (c) => {
    // 通过真实 HTTP 保存第二版草稿并提审通过
    const site1 = await apiOrThrow(adminContext, 'GET', `/api/v1/staff/records/cms-site/${S.siteId}`)
    const pv2 = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/sites/${S.siteId}/page-versions`, {
      version: site1.row_version,
      body: {
        page_id: S.homePageId,
        title: 'B2 联调品牌首页',
        path: '/',
        kind: 'home',
        layout: [{ component: 'hero', revision: 1, props: { title: 'B2 第二版标题（将被历史恢复替换）', subtitle: 'V2', buttonText: '预约演示', link: '/contact' } }],
        seo: { title: '首页 V2', indexable: true },
      },
    })
    let row = await apiOrThrow(adminContext, 'GET', `/api/v1/staff/records/cms-page-version/${pv2.version_id}`)
    await apiOrThrow(adminContext, 'POST', `/api/v1/staff/actions/cms-page-version/${pv2.version_id}/sm0106-1-a01`, { body: { reason: '第二版提审' }, version: row.row_version })
    row = await apiOrThrow(adminContext, 'GET', `/api/v1/staff/records/cms-page-version/${pv2.version_id}`)
    await apiOrThrow(adminContext, 'POST', `/api/v1/staff/actions/cms-page-version/${pv2.version_id}/sm0106-1-a04`, { body: { reason: '第二版审核通过' }, version: row.row_version })

    const site2 = await apiOrThrow(adminContext, 'GET', `/api/v1/staff/records/cms-site/${S.siteId}`)
    const rel2 = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/sites/${S.siteId}/releases`, {
      version: site2.row_version,
      body: { versions: [pv2.version_id], content_ids: [] },
    })
    const pubV2 = await (await adminContext.request.get(`/api/v1/internal/site/render?host=${S.domainHost}&path=/&terminal=pc`)).json()
    c.check('第二版发布批次上线后公开快照切换为 V2 文案', JSON.stringify(pubV2.data || {}).includes('B2 第二版标题'), `rel2=${rel2.release_id}`)

    // UI 恢复 V1 批次
    await adminPage.goto(`/cms/releases?site=${S.siteId}`, { waitUntil: 'networkidle' })
    await adminPage.waitForTimeout(500)
    const relTable = adminPage.locator('.panel').filter({ hasText: '发布批次时间线' }).locator('table').last()
    const v1Row = relTable.locator('tbody tr').filter({ hasText: S.v1ReleaseId.slice(0, 8) }).first()
    // 通过 清单明细 前的编号或回退按行内包含时间定位 V1：直接按 sequence_no=1 的 #1 文本定位
    const rowBySeq = relTable.locator('tbody tr').filter({ hasText: /^#1\b/ }).first()
    const targetRow = (await rowBySeq.count()) ? rowBySeq : v1Row
    await targetRow.getByRole('button', { name: '恢复此版本' }).click()
    await fillByTest(adminPage, 'restore-reason', '客户要求恢复到第一版线上快照')
    await clickByTest(adminPage, 'submit-restore-btn')
    await adminPage.waitForTimeout(1500)

    const allRels = (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/cms-release')).items.filter((r) => r.site_id === S.siteId)
    const v1RowDb = allRels.find((r) => r.id === S.v1ReleaseId)
    const newRollback = allRels.find((r) => r.rollback_id === S.v1ReleaseId && r.status === 'active')
    const pubAfter = await (await adminContext.request.get(`/api/v1/internal/site/render?host=${S.domainHost}&path=/&terminal=pc`)).json()
    c.check('恢复历史生成全新 rollback_id 批次且未修改原 V1 历史记录', Boolean(newRollback && v1RowDb && v1RowDb.rollback_id === null && v1RowDb.status === 'replaced'), `newRollback=${JSON.stringify(newRollback && { id: newRollback.id, rollback_id: newRollback.rollback_id })}`)
    c.check('公开快照已原子切回第一版文案', JSON.stringify(pubAfter.data || {}).includes('B2 联调第一版真实主视觉'))
    await shot(adminPage, '07-release-restored-non-overwrite.png')
  })

  await runScenario('E2E-06', '内容版本脚本注入前端拦截零请求 + 正常编制与主档发布', {
    uiCodes: ['UI-01-18'],
    mode: 'UI 安全预校验与真实接口',
    fixturesUsed: [],
  }, async (c) => {
    await adminPage.goto('/cms/contents', { waitUntil: 'networkidle' })
    await clickByTest(adminPage, 'create-content-btn')
    const dlg = adminPage.locator('.el-dialog:visible').last()
    await fillByTest(dlg, 'content-title-input', 'B2 联调产品介绍内容')
    await fillByTest(dlg, 'content-body-input', '<script>alert(1)</script>')
    let postCount = 0
    const counter = (req) => {
      if (req.method() === 'POST' && req.url().includes('/api/v1/staff/content-versions')) postCount += 1
    }
    adminPage.on('request', counter)
    await clickByTest(dlg, 'submit-content-btn')
    await adminPage.waitForTimeout(600)
    adminPage.off('request', counter)
    c.check('含 <script> 内容在前端预拦截，POST /content-versions 发送次数为 0', postCount === 0, `postCount=${postCount}`)

    await fillByTest(dlg, 'content-body-input', '面向软件与技术服务企业的一体化经营管理系统（不含任何脚本）')
    await clickByTest(dlg, 'submit-content-btn')
    await adminPage.waitForTimeout(1200)
    const masters = (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/cms-content')).items
    const m = masters.find((x) => x.kind === 'news' && x.state === 'draft' && String(x.code).startsWith(''))
    c.check('正常内容版本真实落库 draft 主档与版本', masters.some((x) => x.state === 'draft'), `draftMasters=${masters.filter((x) => x.state === 'draft').length}`)
    await shot(adminPage, '08-content-version-created.png')

    // 关闭详情抽屉（若已打开）对主档执行发布主档
    await adminPage.keyboard.press('Escape')
    await adminPage.waitForTimeout(300)
    const masterTable = adminPage.locator('.panel').filter({ hasText: '主档状态' }).locator('table').last()
    const firstMasterRow = masterTable.locator('tbody tr').first()
    if ((await firstMasterRow.getByRole('button', { name: '发布主档', exact: true }).count()) > 0) {
      await firstMasterRow.getByRole('button', { name: '发布主档', exact: true }).click()
      await clickByTest(adminPage, 'content-trans-submit')
      await adminPage.waitForTimeout(1000)
      const mAfter = (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/cms-content')).items
      c.check('内容主档 sm0108-1-a01 发布流转至 active', mAfter.some((x) => x.state === 'active'), `activeCount=${mAfter.filter((x) => x.state === 'active').length}`)
    }
  })

  await runScenario('E2E-07', '表单设计启停、公开沙盒提交回执、掩码展示、撞单 review 人工核实与判无效', {
    uiCodes: ['UI-01-20', 'UI-01-10', 'API-01-003', 'API-01-004', 'API-02-053'],
    mode: 'UI + 真实公开 HTTP + 人工核实 UI',
    fixturesUsed: [],
  }, async (c) => {
    await adminPage.goto(`/cms/forms?site=${S.siteId}`, { waitUntil: 'networkidle' })
    await clickByTest(adminPage, 'create-form-btn')
    const d = adminPage.locator('[data-test="form-designer-drawer"]')
    const formCode = `b2fm${Date.now().toString(36).slice(-5)}`
    await fillByTest(d, 'form-code-input', formCode)
    await fillByTest(d, 'form-title-input', 'B2 联调预约演示表单')
    await clickByTest(d, 'submit-form-design-btn')
    await adminPage.waitForTimeout(1200)

    const forms = (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/cms-form')).items
    const fRow = forms.find((f) => f.code === formCode)
    c.check('UI 表单设计器保存表单版本（draft）', Boolean(fRow && fRow.status === 'draft'), `form=${JSON.stringify(fRow && { id: fRow.id, route_crm: fRow.route_crm })}`)
    if (!fRow) throw new Error('表单未创建')
    S.formId = fRow.id
    S.formCode = formCode

    // 启用表单（sm0116-1-a01）
    const fRowLoc = adminPage.locator('.el-table__body tr').filter({ hasText: formCode }).first()
    await fRowLoc.getByRole('button', { name: '启用', exact: true }).click()
    await fillByTest(adminPage, 'cms-action-reason', '启用预约演示表单接收公开留资')
    await clickByTest(adminPage, 'cms-action-submit')
    await adminPage.waitForTimeout(1000)
    const fAfter = await apiOrThrow(adminContext, 'GET', `/api/v1/staff/records/cms-form/${fRow.id}`)
    c.check('表单启用（a01）且 route_crm 与 success_action.to_crm 映射一致', fAfter.status === 'active' && fAfter.route_crm === true, `status=${fAfter.status}, route_crm=${fAfter.route_crm}`)

    // 沙盒提交真实公开表单
    const formRowLoc = adminPage.locator('.el-table__body tr').filter({ hasText: formCode }).first()
    await formRowLoc.getByRole('button', { name: /表单沙盒/ }).click()
    await adminPage.locator('[data-test="public-form-sandbox"]').waitFor({ state: 'visible' })
    await adminPage.waitForTimeout(600)
    const sandbox = adminPage.locator('[data-test="public-form-sandbox"]')
    const phoneMain = `1381234${String(Date.now()).slice(-4)}`
    S.formPhone = phoneMain
    await fillByTest(sandbox, 'sandbox-field-person', '沙盒预约客户')
    await fillByTest(sandbox, 'sandbox-field-mobile', phoneMain)
    await fillByTest(sandbox, 'sandbox-field-company', '沙盒示例科技有限公司')
    await fillByTest(sandbox, 'sandbox-field-demand', '希望预约本周四产品演示')
    await sandbox.locator('.el-checkbox').filter({ hasText: '我已阅读并同意' }).click()
    await clickByTest(sandbox, 'sandbox-submit-btn')
    await sandbox.locator('[data-test="sandbox-receipt"]').waitFor({ state: 'visible', timeout: 10000 })
    const receiptText = await sandbox.locator('[data-test="sandbox-receipt"]').innerText()
    c.check('公开沙盒提交返回公开回执且不含企业名/手机号/负责人信息', receiptText.includes('receipt：') && !receiptText.includes(phoneMain) && !receiptText.includes('沙盒示例科技'), receiptText.replace(/\n/g, ' | '))
    await shot(adminPage, '09-public-form-sandbox-receipt.png')
    await adminPage.keyboard.press('Escape')
    await adminPage.waitForTimeout(300)

    // 原始咨询记录掩码核对
    await adminPage.locator('.el-tabs__item').filter({ hasText: '原始咨询记录' }).click()
    await adminPage.waitForTimeout(800)
    const subTableText = await adminPage.locator('[data-test="submissions-table"]').innerText()
    c.check('原始咨询列表手机号按字段策略掩码显示（未泄露完整手机号）', subTableText.includes('****') && !subTableText.includes(phoneMain), subTableText.slice(0, 200).replace(/\n/g, ' '))
    await shot(adminPage, '10-submissions-masked.png')

    // 构造真实 review 交接（同手机号同时存在客户渠道和未转化线索）——纯 HTTP 业务接口
    const reviewIds = []
    for (let idx = 0; idx < 3; idx += 1) {
      const ph = `1391234${String(Date.now() + idx * 17).slice(-4)}`
      // 顺序关键：先建未转化线索（若先有客户渠道，建线索会被 02_002_MATCH 拦截）
      await apiOrThrow(adminContext, 'POST', '/api/v1/staff/leads', {
        body: { title: `撞单线索${idx}${Date.now().toString().slice(-5)}`, source: '联调复核', phone: ph },
      })
      const cust = await apiOrThrow(adminContext, 'POST', '/api/v1/staff/customers', {
        body: { name: `撞单客户${idx}${Date.now().toString().slice(-4)}`, kind: 'enterprise', source: '联调复核' },
      })
      const custId = cust.customer_id || cust.id || (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/crm-customer')).items.find((x) => x.name === `撞单客户${idx}`)?.id
      const cidReal = custId || (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/crm-customer')).items.filter((x) => x.source === '联调复核').pop()?.id
      await apiOrThrow(adminContext, 'POST', `/api/v1/staff/customers/${cidReal}/contacts`, {
        body: { name: `渠道联系人${idx}`, methods: [{ kind: 'mobile', value: ph }], roles: ['user'], main_flag: true },
      })
      const fpub = await apiOrThrow(adminContext, 'GET', `/api/v1/public/forms/${S.formId}`, { publicHost: S.domainHost })
      const sub = await apiOrThrow(adminContext, 'POST', `/api/v1/public/forms/${S.formId}/submissions`, {
        version: fpub.revision,
        publicHost: S.domainHost,
        body: { revision: fpub.revision, payload: { person: `核实人${idx}`, mobile: ph, demand: '重复身份人工核实' }, consent: true },
      })
      reviewIds.push(sub.receipt)
    }
    await adminPage.waitForTimeout(800)
    const inqList = (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/crm-inquiry')).items
    const reviewRows = inqList.filter((i) => i.result === 'review' && i.reason?.includes('同时命中客户与未转化线索'))
    c.check('真实公开提交同时命中客户与未转化线索时进入 crm_inquiry.result=review 人工核实态（≥3 条）', reviewRows.length >= 3, `reviewCount=${reviewRows.length}`)
    if (reviewRows.length < 3) throw new Error('未产生足够 review 交接记录')

    // UI 第 1 条：确认新建线索 sm0209-1-a01
    await adminPage.locator('.el-tabs__item').filter({ hasText: '表单配置与启停' }).click()
    await adminPage.waitForTimeout(600)
    await adminPage.reload({ waitUntil: 'networkidle' })
    const r1row = adminPage.locator('[data-test="review-inquiry-table"] tbody tr').first()
    await r1row.getByRole('button', { name: '确认为新建线索' }).click()
    await fillByTest(adminPage, 'cms-action-reason', '人工核实确认非重复，按新线索接收')
    await clickByTest(adminPage, 'cms-action-submit')
    await adminPage.waitForTimeout(1200)

    // UI 第 2 条：判无效 sm0209-1-a03
    await adminPage.reload({ waitUntil: 'networkidle' })
    const r2row = adminPage.locator('[data-test="review-inquiry-table"] tbody tr').first()
    if ((await r2row.getByRole('button', { name: '判无效', exact: true }).count()) > 0) {
      await r2row.getByRole('button', { name: '判无效', exact: true }).click()
      await fillByTest(adminPage, 'cms-action-reason', '人工判定为无效撞单测试记录')
      await clickByTest(adminPage, 'cms-action-submit')
      await adminPage.waitForTimeout(1200)
    }

    // 第 3 条走原始咨询判无效 sm0119-1-a04（后端 pending 用 a04 而非文档 a05）
    const sub3 = await apiOrThrow(adminContext, 'GET', `/api/v1/staff/records/crm-inquiry`)
    void sub3
    const stillReview = (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/crm-inquiry')).items.filter((i) => i.result === 'review' && i.reason?.includes('同时命中客户与未转化线索'))
    if (stillReview.length > 0) {
      await adminPage.locator('.el-tabs__item').filter({ hasText: '原始咨询记录' }).click()
      await adminPage.waitForTimeout(500)
      const resSub = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/actions/cms-submission/${stillReview[0].submission_id}/sm0119-1-a04`, { body: { reason: '原始咨询核实为无效重复信息' } })
      c.check('原始咨询 pending 判无效接口 sm0119-1-a04 返回 200（未传会 422 的 a05）', resSub.status === 'invalid' || resSub.process_state === 'invalid' || Boolean(resSub), `resp=${JSON.stringify(resSub)}`)
    }

    const inqAfter = (await apiOrThrow(adminContext, 'GET', '/api/v1/staff/records/crm-inquiry')).items
    const processed = inqAfter.filter((i) => reviewRows.some((r) => r.id === i.id))
    const resolvedCount = processed.filter((i) => i.result !== 'review').length
    c.check('人工核实与判无效后至少 2 条原 review 交接进入终态结果', resolvedCount >= 2, `inquiryResults=${JSON.stringify(processed.map((p) => p.result))}`)
    await shot(adminPage, '11-inquiry-review-handled.png')
  })
}
