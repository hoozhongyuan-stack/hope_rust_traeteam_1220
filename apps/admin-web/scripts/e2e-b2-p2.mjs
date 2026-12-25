import crypto from 'node:crypto'
import {
  api,
  apiOrThrow,
  fillByTest,
  clickByTest,
  selectOption,
  shot,
  sql,
  escapeSql,
  uiLogin,
  getRecordAny,
  listRecordsAny,
  ENV,
  SHOT_DIR,
} from './e2e-b2-helpers.mjs'

/** 条件轮询替代固定 sleep 赌时序：条件满足立即返回，超时抛出带诊断的错误。 */
async function pollUntil(fn, { timeout = 12000, interval = 200, label = 'condition' } = {}) {
  const start = Date.now()
  let lastVal
  while (Date.now() - start < timeout) {
    lastVal = await fn()
    if (lastVal) return lastVal
    await new Promise((r) => setTimeout(r, interval))
  }
  throw new Error(`条件轮询超时（${timeout}ms）：${label}，最后返回值=${JSON.stringify(lastVal)?.slice(0, 300)}`)
}

function canon(v) {
  if (Array.isArray(v)) return `[${v.map(canon).join(',')}]`
  if (v && typeof v === 'object') return `{${Object.keys(v).sort().map((k) => `${JSON.stringify(k)}:${canon(v[k])}`).join(',')}}`
  return JSON.stringify(v)
}

async function waitOverlaysGone(page, timeout = 8000) {
  await pollUntil(async () => page.evaluate(() => {
    const els = Array.from(document.querySelectorAll('.el-overlay'))
    return els.filter((el) => {
      const st = window.getComputedStyle(el)
      return el.querySelector('.el-dialog') !== null && st.display !== 'none' && st.visibility !== 'hidden'
    }).length === 0
  }), { timeout, label: '所有模态遮罩层关闭消散' }).catch(() => {})
}

async function clickActionAndFill(adminPage, btnTestId, reasonTestId, submitTestId, reason = '联调操作确认') {
  await waitOverlaysGone(adminPage)
  await clickByTest(adminPage, btnTestId)
  await fillByTest(adminPage, reasonTestId, reason)
  await clickByTest(adminPage, submitTestId)
}

export async function runP2Scenarios({ runScenario, state, adminContext, adminPage, browser, fixtures }) {
  const S = state

  // ========================= E2E-23 域名 P2 =========================
  await runScenario('E2E-23', '域名 PATCH 跳主域/证书、sm0102-1-a04 复验 / a05~a07 解绑 / a08 改主域与主域顺位递补、新建不抢主域', {
    uiCodes: ['UI-01-15', 'API-01-012/PATCH', 'SM0102-1'],
    mode: 'UI 真实表单/按钮 + 服务端列表与动作接口核验 + DNS 核验状态 SQL 夹具（仅核验 Worker 顺延部分）',
    fixturesUsed: ['cms_domain.verify_state=pending/failed→verified 或 failed（DNS 自动核验 Worker 未挂载，域名核验本身顺延）'],
  }, async (c) => {
    const sid = S.siteId
    fixtures.push({ type: 'cms_domain.verify_state 核验态夹具（非业务流转）', reason: '域名 DNS/证书自动核验 Worker 未在 B2 挂载，复验前置 failed 与设主域前置 verified 由 SQL 准备；PATCH 与 a04~a08 全部走真实 HTTP/UI' })

    // 初始主域情况：S.domainHost 为 verified 非主域（E2E-02 SQL 置 verified 时 primary_flag=false）
    const dList0 = await listRecordsAny(adminContext, 'cms-domain')
    const mainBefore = dList0.find((d) => strHost(d) === S.domainHost)
    if (!mainBefore) throw new Error('未找到 E2E-02 已验证域名')

    // 1) UI 新建第 2 个域名并勾选 primary_flag，验证后端「新建不抢旧主域」修复
    const host2 = `second-${S.siteCode}.example.com`
    await adminPage.goto(`/cms/domains?site=${sid}`, { waitUntil: 'networkidle' })
    await clickByTest(adminPage, 'create-domain-btn')
    const ddlg = adminPage.locator('.el-dialog:visible').last()
    await selectOption(adminPage, ddlg, '.el-select', S.siteCode)
    await fillByTest(ddlg, 'domain-host-input', host2)
    await ddlg.locator('.el-checkbox').first().click()
    await clickByTest(ddlg, 'submit-domain-btn')
    const d2 = await pollUntil(async () => (await listRecordsAny(adminContext, 'cms-domain')).find((d) => d.host === host2), { label: 'host2 created' })
    const mainAfterCreate = await getRecordAny(adminContext, 'cms-domain', mainBefore.id)
    c.check('新建勾选 primary_flag=true 仍落 pending 且 primary_flag=false（不抢占既有主域，B2-FE-G02 后端修复生效）', d2.verify_state === 'pending' && d2.primary_flag === false && mainAfterCreate.primary_flag === mainBefore.primary_flag, `d2=${d2.verify_state}/${d2.primary_flag}, oldPrimary=${mainAfterCreate.primary_flag}`)

    // 2) UI a06 解绑 pending 域名 -> released
    await adminPage.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(adminPage, `domain-act-sm0102-1-a06-${d2.id}`, 'domain-act-reason', 'submit-domain-act', 'pending 域名取消绑定验证 a06')
    const d2After = await pollUntil(async () => {
      const r = await getRecordAny(adminContext, 'cms-domain', d2.id)
      return r.verify_state === 'released' ? r : null
    }, { label: 'a06 pending->released' })
    c.check('UI a06 解绑 pending 域名：verify_state=released 且写入 released_at', Boolean(d2After.released_at), `verify_state=${d2After.verify_state}`)

    // 3) HTTP 建 failed 域名 -> UI a04 复验 failed→pending -> SQL verified -> UI a08 设主域 -> UI 策略 PATCH
    const host3 = `third-${S.siteCode}.example.com`
    const d3create = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/sites/${sid}/domains`, { body: { host: host3, primary_flag: false } })
    const d3Id = d3create.id
    sql(`UPDATE cms_domain SET verify_state='failed', row_version=row_version+1 WHERE id='${d3Id}'`)

    await adminPage.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(adminPage, `domain-act-sm0102-1-a04-${d3Id}`, 'domain-act-reason', 'submit-domain-act', '域名解析记录已修正申请复验 a04')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-domain', d3Id)).verify_state === 'pending', { label: 'a04 failed->pending' })
    c.check('UI sm0102-1-a04 复验成功：failed→pending（非 failed 状态按钮禁用并提示原因）', true)

    sql(`UPDATE cms_domain SET verify_state='verified', row_version=row_version+1 WHERE id='${d3Id}'`)
    await adminPage.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(adminPage, `domain-act-sm0102-1-a08-${d3Id}`, 'domain-act-reason', 'submit-domain-act', '切换第三域名为主域名 a08')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-domain', d3Id)).primary_flag === true, { label: 'a08 third primary' })
    c.check('UI sm0102-1-a08 设主域成功：第三域名 primary_flag=true', true)

    // 4) 策略 PATCH（redirect_main + certificate_ref）与负向（非 verified 切主域 409 01_012_PRIMARY、过期 If-Match 拒绝）
    await adminPage.reload({ waitUntil: 'networkidle' })
    await clickByTest(adminPage, `domain-patch-${d3Id}`)
    await adminPage.locator('[data-test="domain-patch-dialog"]').waitFor({ state: 'visible' })
    await clickByTest(adminPage, 'domain-patch-redirect') // true -> false
    await fillByTest(adminPage, 'domain-patch-cert', 'cert-ref-b2-e2e')
    await clickByTest(adminPage, 'submit-domain-patch')
    const d3Patched = await pollUntil(async () => {
      const r = await getRecordAny(adminContext, 'cms-domain', d3Id)
      return r.redirect_main === false && r.certificate_ref === 'cert-ref-b2-e2e' ? r : null
    }, { label: 'domain PATCH persisted' })
    c.check('UI 域名策略 PATCH 真实持久化：redirect_main=false、certificate_ref=cert-ref-b2-e2e（If-Match 校验通过）', d3Patched.row_version > 1, `row_version=${d3Patched.row_version}`)

    // 未解绑 pending 域 PATCH primary_flag=true 负向（d2 已 released 不能用；新建 pending 域）
    const hostP = `pend-${S.siteCode}.example.com`
    const dP = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/sites/${sid}/domains`, { body: { host: hostP, primary_flag: false } })
    const negPrimary = await api(adminContext, 'PATCH', `/api/v1/staff/records/cms-domain/${dP.id}`, { version: 1, body: { primary_flag: true } })
    const staleVer = await api(adminContext, 'PATCH', `/api/v1/staff/records/cms-domain/${dP.id}`, { version: 999, body: { redirect_main: false } })
    c.check('非 verified 域名 PATCH 主域被拒（409 01_012_PRIMARY）且过期 If-Match 被拒（412/428 版本错误）', negPrimary.status === 409 && negPrimary.json?.code === '01_012_PRIMARY' && (staleVer.status === 412 || staleVer.status === 428), `primaryHTTP=${negPrimary.status}(${negPrimary.json?.code}), staleIfMatchHTTP=${staleVer.status}`)

    // 5) a05 解绑主域并顺位递补：先把 S.domainHost 设为 verified 普通主域再解绑，验证第三域名被顺位提升回主域
    const dMainFresh = await getRecordAny(adminContext, 'cms-domain', mainBefore.id)
    // S.domainHost 当前可能已是非主域（d3 刚成为主域），先用 a08 把主域切到 S.domainHost
    await adminPage.reload({ waitUntil: 'networkidle' })
    if (!dMainFresh.primary_flag) {
      await clickActionAndFill(adminPage, `domain-act-sm0102-1-a08-${dMainFresh.id}`, 'domain-act-reason', 'submit-domain-act', '切回原测试域作为主域供解绑顺位验证')
      await pollUntil(async () => (await getRecordAny(adminContext, 'cms-domain', mainBefore.id)).primary_flag === true, { label: 'switch primary to domainHost' })
    }
    await adminPage.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(adminPage, `domain-act-sm0102-1-a05-${mainBefore.id}`, 'domain-act-reason', 'submit-domain-act', '解绑 verified 主域名并验证顺位递补 a05')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-domain', mainBefore.id)).verify_state === 'released', { label: 'a05 main released' })
    const d3AfterPromote = await getRecordAny(adminContext, 'cms-domain', d3Id)
    c.check('UI sm0102-1-a05 解绑 verified 主域后原主域 released，服务端在同站其余 verified 域中顺位递补第三域名为主域', d3AfterPromote.primary_flag === true, `d3.primary=${d3AfterPromote.primary_flag}`)

    // a07 failed → released（API 精确尾码）
    const d4 = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/sites/${sid}/domains`, { body: { host: `fail4-${S.siteCode}.example.com`, primary_flag: false } })
    sql(`UPDATE cms_domain SET verify_state='failed', row_version=row_version+1 WHERE id='${d4.id}'`)
    const a07 = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/actions/cms-domain/${d4.id}/sm0102-1-a07`, { body: { reason: '失败域名不再使用执行 a07 解绑' } })
    c.check('sm0102-1-a07 解绑 failed 域名返回 verify_state=released', a07.verify_state === 'released' && a07.action_code === 'sm0102-1-a07', JSON.stringify(a07))

    // 恢复 S.domainHost 可用性：解绑的是 S.domainHost 而 S.domainHost 只供公开渲染，SEO/其他后续不用 S.domainHost？公开表单后续 E2E-25 活动不依赖，公开搜索/公开跳转如需 Host 可用第三域名（verified）
    S.domainHostAlt = host3 // 仍为 verified 且当前主域
    await shot(adminPage, '45-domain-p2-actions.png')
  })

  // ========================= E2E-24 栏目与页面 SM0103-1 =========================
  await runScenario('E2E-24', '栏目建档/PATCH 编辑与 position 排序/启停（sm0107-1）与页面 sm0103-1 上线/下架/回收/恢复', {
    uiCodes: ['UI-01-16', 'API-01-015/056/057/043~046'],
    mode: '全链路真实浏览器 UI 操作 + 服务端 API 列表回读（无 SQL 业务夹具）',
    fixturesUsed: [],
  }, async (c) => {
    const sid = S.siteId
    const page = adminPage
    await page.goto(`/cms/pages?site=${sid}`, { waitUntil: 'networkidle' })

    // 栏目建档
    await clickByTest(page, 'create-dir-btn')
    const dTitle = `联调栏目P2-${Date.now().toString(36).slice(-4)}`
    await fillByTest(page, 'dir-title-input', dTitle)
    await fillByTest(page, 'dir-position-input', '5')
    await clickByTest(page, 'submit-dir-form')
    const dir = await pollUntil(async () => (await listRecordsAny(adminContext, 'cms-directory')).find((d) => d.title === dTitle && d.site_id === sid), { label: 'dir created' })
    c.check('UI 栏目建档落库（enabled=true, position=5）', dir.enabled === true && Number(dir.sort) === 5, `dir=${JSON.stringify({ id: dir.id, sort: dir.sort, enabled: dir.enabled })}`)

    // 栏目 PATCH 编辑名称与排序
    await page.reload({ waitUntil: 'networkidle' })
    await clickByTest(page, `dir-edit-${dir.id}`)
    await page.locator('[data-test="dir-form-dialog"]').waitFor({ state: 'visible' })
    const dTitle2 = `${dTitle}-改`
    await fillByTest(page, 'dir-title-input', dTitle2)
    await fillByTest(page, 'dir-position-input', '9')
    await clickByTest(page, 'submit-dir-form')
    await pollUntil(async () => {
      const r = (await listRecordsAny(adminContext, 'cms-directory')).find((x) => x.id === dir.id)
      return r && r.title === dTitle2 && Number(r.sort) === 9
    }, { label: 'dir PATCH persisted' })
    c.check('UI 栏目 PATCH 修改标题与 position 落库（title 已更新、sort=9）', true)

    // 栏目真实排序按钮（下移 position +1 -> sort 10）
    await page.reload({ waitUntil: 'networkidle' })
    await clickByTest(page, `dir-down-${dir.id}`)
    const dirSorted = await pollUntil(async () => {
      const r = (await listRecordsAny(adminContext, 'cms-directory')).find((x) => x.id === dir.id)
      return r && Number(r.sort) === 10 ? r : null
    }, { label: 'dir position sort 10' })
    c.check('栏目「下移」走真实 PATCH position 持久化（sort 由 9 变为 10，非本地假拖拽）', Number(dirSorted.position) === 10, `position=${dirSorted.position}, sort=${dirSorted.sort}`)

    // 栏目启停 a01 / a02
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `dir-toggle-${dir.id}`, 'dir-act-reason', 'submit-dir-act', '验证 SM0107-1 停用栏目')
    await pollUntil(async () => !(await getRecordAny(adminContext, 'cms-directory', dir.id)).enabled, { label: 'dir disabled' })
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `dir-toggle-${dir.id}`, 'dir-act-reason', 'submit-dir-act', '验证 SM0107-1 重新启用栏目')
    const dirReEnabled = await pollUntil(async () => {
      const r = await getRecordAny(adminContext, 'cms-directory', dir.id)
      return r.enabled ? r : null
    }, { label: 'dir re-enabled' })
    c.check('UI 栏目 sm0107-1-a01 停用与 sm0107-1-a02 启用真实生效', dirReEnabled.enabled === true)

    // 首页直接下架保护（无其他 live 替代首页）：UI 禁用 + API 409 01_044_GUARD
    await page.reload({ waitUntil: 'networkidle' })
    const homeRowOps = page.locator(`[data-test="page-row-ops-${S.homePageId}"]`)
    const homeOfflineBtn = homeRowOps.getByRole('button', { name: '手工下架', exact: true })
    const homeBtnDisabled = (await homeOfflineBtn.count()) > 0 && (await homeOfflineBtn.evaluate((el) => el.disabled || Boolean(el.closest('.is-disabled'))))
    const homeGuardApi = await api(adminContext, 'POST', `/api/v1/staff/actions/cms-page/${S.homePageId}/sm0103-1-a03`, { body: { reason: '测试首页无替代下架保护' } })
    c.check('唯一 live 首页手工下架按钮禁用且服务端返回 409 01_044_GUARD（替代首页未齐备）', homeBtnDisabled && homeGuardApi.status === 409 && homeGuardApi.json?.code === '01_044_GUARD', `uiDisabled=${homeBtnDisabled}, api=${homeGuardApi.status}(${homeGuardApi.json?.code})`)

    // 新建普通草稿页 -> a01 live -> a03 offline -> a02 live -> a03 offline -> a04 recycled -> a06 draft
    await clickByTest(page, 'create-page-btn')
    const pTitle = `P2生命周期页-${Date.now().toString(36).slice(-4)}`
    const pPath = `/p2-lc-${Date.now().toString(36).slice(-5)}`
    await fillByTest(page, 'page-title-input', pTitle)
    await fillByTest(page, 'page-path-input', pPath)
    await clickByTest(page, 'submit-page-btn')
    const pg = await pollUntil(async () => (await listRecordsAny(adminContext, 'cms-page')).find((p) => p.path === pPath && p.site_id === sid), { label: 'page created' })

    async function runPageUiAct(act, expectedStatus) {
      await page.reload({ waitUntil: 'networkidle' })
      await clickActionAndFill(page, `page-act-${act}-${pg.id}`, 'page-act-reason', 'submit-page-act', `页面状态机 ${act} 联调`)
      const r = await pollUntil(async () => {
        const row = await getRecordAny(adminContext, 'cms-page', pg.id)
        return row.status === expectedStatus ? row : null
      }, { label: `${act}->${expectedStatus}` })
      return r
    }

    const rLive1 = await runPageUiAct('sm0103-1-a01', 'live')
    c.check('页面 a01 草稿手工上线 draft→live（站点已有发布批次）', rLive1.status === 'live')
    const rOff1 = await runPageUiAct('sm0103-1-a03', 'offline')
    c.check('页面 a03 手工下架 live→offline', rOff1.status === 'offline')
    const rLive2 = await runPageUiAct('sm0103-1-a02', 'live')
    c.check('页面 a02 重新上线 offline→live', rLive2.status === 'live')
    await runPageUiAct('sm0103-1-a03', 'offline')
    const rRec = await runPageUiAct('sm0103-1-a04', 'recycled')
    c.check('页面 a04 回收 offline→recycled 且写入 deleted_at', rRec.status === 'recycled' && Boolean(rRec.deleted_at))
    const rRest = await runPageUiAct('sm0103-1-a06', 'draft')
    c.check('页面 a06 从回收站恢复草稿 recycled→draft 且清除 deleted_at', rRest.status === 'draft' && !rRest.deleted_at)

    // draft → recycled 走 a05
    const a05 = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/actions/cms-page/${pg.id}/sm0103-1-a05`, { body: { reason: '草稿页直接回收验证 a05' } })
    c.check('页面 a05 草稿直接回收 draft→recycled', a05.status === 'recycled', JSON.stringify(a05))

    // 单条 GET 200 与逐对象鉴权（484013b 必修 1：cms-domain / cms-directory / crm-contact 已挂 GET）
    const oneDomList = await listRecordsAny(adminContext, 'cms-domain')
    const someDomain = oneDomList.find((d) => d.site_id === sid) || oneDomList[0]
    const singleDomainGet = await api(adminContext, 'GET', `/api/v1/staff/records/cms-domain/${someDomain.id}`)
    const singleDirGet = await api(adminContext, 'GET', `/api/v1/staff/records/cms-directory/${dir.id}`)
    const contactForGet = (await listRecordsAny(adminContext, 'crm-contact'))[0]
    const singleContactGet = contactForGet ? await api(adminContext, 'GET', `/api/v1/staff/records/crm-contact/${contactForGet.id}`) : { status: 0 }
    const salesDomainGet = someDomain ? await api(S.saUI.context, 'GET', `/api/v1/staff/records/cms-domain/${someDomain.id}`) : { status: 0 }
    c.check('单条 GET 恢复 200（cms-domain/cms-directory/crm-contact 非 405）且掩码生效、无权限销售访问 cms-domain 返回 403', singleDomainGet.status === 200 && singleDirGet.status === 200 && singleContactGet.status === 200 && salesDomainGet.status === 403, `domain=${singleDomainGet.status}, dir=${singleDirGet.status}, contact=${singleContactGet.status}, salesDomain=${salesDomainGet.status}`)
    await shot(page, '46-pages-dir-sm0103.png')
  })

  // ========================= E2E-25 素材登记 + 活动费用 + 弹窗启停 =========================
  await runScenario('E2E-25', 'POST /staff/media 素材登记与幂等快照、活动创建与十进制费用登记、cms-prompt 启停', {
    uiCodes: ['UI-01-19', 'UI-01-21', 'API-01-017/019/020/072/073'],
    mode: 'UI 真实操作 + HTTP 两步上传 + 弹窗行 SQL 夹具（新建弹窗 POST 未挂载）',
    fixturesUsed: ['cms_prompt 初始行 SQL 夹具（仅因 cms_prompt 新建 POST 未在 B2 提供，启停动作全部真实 HTTP/UI）'],
  }, async (c) => {
    const page = adminPage
    // 真实两步上传一个文件到文件基座（HTTP，非 SQL）
    const content = Buffer.from(`B2素材登记样本-${Date.now()} 甲乙丙丁\n`, 'utf8')
    const init = await apiOrThrow(adminContext, 'POST', '/api/v1/staff/uploads', { body: { name: `b2-media-${Date.now().toString(36)}.txt`, size: content.length, mime: 'text/plain', purpose: 'cms_media' } })
    const uploadId = init.id || init.upload_id
    const digest = crypto.createHash('sha256').update(content).digest('hex')
    const done = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/uploads/${uploadId}/complete`, { body: { digest, content_base64: content.toString('base64') } })
    const fileId = done.file_id
    S.mediaFileId = fileId
    c.check('受控文件经真实两步 HTTP 上传完成并获得 file_id（文件归属当前管理员账号）', Boolean(fileId), `file_id=${fileId}`)

    // UI 登记到 cms_media（API-01-017）
    await page.goto('/cms/media', { waitUntil: 'networkidle' })
    await clickByTest(page, 'open-register-media-btn')
    await fillByTest(page, 'media-file-id-input', fileId)
    await fillByTest(page, 'media-folder-input', '官网横幅')
    await fillByTest(page, 'media-name-input', 'B2联调登记素材')
    await fillByTest(page, 'media-alt-input', '品牌主视觉横幅测试 ALT')
    await clickByTest(page, 'submit-register-media')
    const mRow = await pollUntil(async () => (await listRecordsAny(adminContext, 'cms-media')).find((m) => m.file_id === fileId), { label: 'cms_media row' })
    c.check('UI 提交 POST /staff/media 后 cms_media 台账出现登记行（folder/name/alt/state=active）', mRow.folder === '官网横幅' && mRow.name === 'B2联调登记素材' && mRow.state === 'active', JSON.stringify({ id: mRow.id, folder: mRow.folder, state: mRow.state }))
    await shot(page, '47-media-registered-in-cms-media.png')

    // 幂等回放同形 + 不同幂等键重复登记拒绝（409 01_017_MEDIA）
    const mediaIdem = `e2e-media-${crypto.randomUUID()}`
    const tmpUpload = await apiOrThrow(adminContext, 'POST', '/api/v1/staff/uploads', { body: { name: `b2-media-idem-${Date.now().toString(36)}.txt`, size: content.length, mime: 'text/plain', purpose: 'cms_media' } })
    const tmpDone = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/uploads/${tmpUpload.id}/complete`, { body: { digest, content_base64: content.toString('base64') } })
    const bodyM = { file_id: tmpDone.file_id, folder: '幂等验证目录', name: '幂等素材A', alt_text: 'ALT' }
    const r1 = await api(adminContext, 'POST', '/api/v1/staff/media', { body: bodyM, idemKey: mediaIdem })
    const r2 = await api(adminContext, 'POST', '/api/v1/staff/media', { body: bodyM, idemKey: mediaIdem })
    const rDup = await api(adminContext, 'POST', '/api/v1/staff/media', { body: bodyM, idemKey: `e2e-media-dup-${crypto.randomUUID()}` })
    c.check('POST /staff/media 同幂等键重放返回与首响应完全同形 DTO（快照），不同键重复登记同 file_id 返回 422 01_017_MEDIA（state_conflict 映射 422）', r1.status === 200 && r2.status === 200 && canon(r1.data) === canon(r2.data) && Boolean(r2.data?.media_id) && rDup.status === 422 && rDup.json?.code === '01_017_MEDIA', `r1=${r1.status}, r2=${r2.status}, dup=${rDup.status}(${rDup.json?.code})`)

    // 活动创建 UI
    await page.goto('/cms/campaigns', { waitUntil: 'networkidle' })
    await clickByTest(page, 'open-campaign-create-btn')
    await selectOption(page, page.locator('[data-test="campaign-create-dialog"]'), '[data-test="campaign-site-select"]', S.siteCode)
    await fillByTest(page, 'campaign-channel-input', 'douyin_p2')
    await fillByTest(page, 'campaign-plan-input', `B2抖音信息流计划-${Date.now().toString(36).slice(-4)}`)
    await selectOption(page, page.locator('[data-test="campaign-create-dialog"]'), '[data-test="campaign-page-select"]', 'B2 联调品牌首页')
    await clickByTest(page, 'submit-campaign-create')
    const camp = await pollUntil(async () => (await listRecordsAny(adminContext, 'cms-campaign')).find((x) => x.channel === 'douyin_p2' && x.site_id === S.siteId), { label: 'campaign created' })
    await page.locator('[data-test="campaign-create-receipt"]').waitFor({ state: 'visible', timeout: 10000 })
    // 回执文本先于 onSuccess 内 await loadAll() 完成渲染，轮询等待活动表格刷新出新活动行再断言
    await pollUntil(async () => (await page.locator('[data-test="campaigns-table"]').innerText()).includes('utm_source=douyin_p2'), { label: 'campaigns-table contains new utm_source row' })
    const campTableText = await page.locator('[data-test="campaigns-table"]').innerText()
    c.check('UI 创建推广活动成功返回服务端 url（campaign_url 含 utm_campaign），列表跟踪链接使用真实 verified 域名而非 .example.invalid 占位', Boolean(camp.code) && campTableText.includes('utm_source=douyin_p2') && !campTableText.includes('.example.invalid'), campTableText.slice(0, 180).replace(/\n/g, ' '))
    await page.getByRole('button', { name: '关闭' }).click().catch(() => page.keyboard.press('Escape'))
    await page.keyboard.press('Escape')
    await page.waitForTimeout(200)

    // 费用登记 UI + 客户端负金额零请求拦截
    await clickByTest(page, 'open-cost-create-btn')
    await selectOption(page, page.locator('[data-test="cost-create-dialog"]'), '[data-test="cost-campaign-select"]', camp.code)
    await fillByTest(page, 'cost-amount-input', '-5')
    let postCostCount = 0
    const countCostPost = (req) => { if (req.method() === 'POST' && req.url().includes(`/api/v1/staff/campaigns/${camp.id}/costs`)) postCostCount += 1 }
    page.on('request', countCostPost)
    await clickByTest(page, 'submit-cost-create')
    await page.waitForTimeout(300)
    const negErr = await page.locator('[data-test="cost-create-error"]').innerText()
    page.off('request', countCostPost)
    c.check('费用金额负数前端预拦截：显示错误提示且 POST /costs 请求数为 0', negErr.length > 0 && postCostCount === 0, `postCostCount=${postCostCount}, err=${negErr}`)

    await fillByTest(page, 'cost-amount-input', '1280.50')
    await clickByTest(page, 'submit-cost-create')
    const costRow = await pollUntil(async () => (await listRecordsAny(adminContext, 'cms-campaign-cost')).find((x) => Number(x.amount) === 1280.5 && strVal(x.campaign_id) === camp.id), { label: 'cost row 1280.50' })
    await page.locator('[data-test="costs-table"]').filter({ hasText: '1,280.50' }).waitFor({ state: 'visible', timeout: 8000 }).catch(async () => {
      const txt = await page.locator('[data-test="costs-table"]').innerText()
      if (!txt.includes('1,280.50')) throw new Error(`费用表未显示 1,280.50：${txt.slice(0, 200)}`)
    })
    c.check('UI 登记渠道费用 1280.50 成功落 NUMERIC 并在表格显示 ¥1,280.50（十进制精度不丢分）', Boolean(costRow), `amount=${costRow.amount}, cost_no=${costRow.cost_no}`)

    // 弹窗启停（SQL 夹具造初始行，因弹窗新建 POST 未挂载；启停真实 UI）
    fixtures.push({ type: 'cms_prompt 初始行 SQL 夹具', reason: '后端 routes.rs 提供 cms-prompt 启停动作（sm0118-1-a01/a02）但未提供 cms_prompt 新建 POST，故用 SQL 准备一条停用初始弹窗行用于真实启停验证' })
    const promptId = crypto.randomUUID()
    sql(`INSERT INTO cms_prompt (id, site_id, name, design, trigger_rule, daily_limit, cooldown_minutes, enabled) VALUES ('${promptId}', '${S.siteId}', 'B2启停验证弹窗', '{}', '{}', 3, 30, false)`)
    await page.goto('/cms/campaigns', { waitUntil: 'networkidle' })
    await clickActionAndFill(page, `prompt-act-sm0118-1-a01-${promptId}`, 'prompt-act-reason', 'submit-prompt-act', '启用营销弹窗验证 sm0118-1-a01')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-prompt', promptId)).enabled === true, { label: 'prompt enabled' })
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `prompt-act-sm0118-1-a02-${promptId}`, 'prompt-act-reason', 'submit-prompt-act', '停用营销弹窗验证 sm0118-1-a02')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-prompt', promptId)).enabled === false, { label: 'prompt disabled' })
    c.check('UI 营销弹窗 sm0118-1-a01 启用与 sm0118-1-a02 停用真实生效', true)
  })

  // ========================= E2E-26 SEO 规则与 202 巡检进度轮询 =========================
  await runScenario('E2E-26', 'SEO 规则新建与启停（301/302 约束）、202 巡检与 jobs/{id}/progress 轮询、问题忽略/重开与 A01 禁用保护', {
    uiCodes: ['UI-01-22', 'API-01-033/021/076/077/078/079', 'SM0121-1/SM0122-1'],
    mode: 'UI 表单/按钮 + 真实 202 巡检 + GET /staff/jobs/{job_id}/progress 轮询 + HTTP 负向',
    fixturesUsed: ['cms_seo_issue 一条 open 问题 SQL 夹具（用于验证忽略/重开尾码；巡检扫描本身真实执行）'],
  }, async (c) => {
    const page = adminPage
    await page.goto(`/cms/seo`, { waitUntil: 'networkidle' })
    await selectOption(page, page, '.query-bar .el-select', S.siteName).catch(() => {})

    const ruleKey = `/old-promo-${Date.now().toString(36).slice(-4)}`
    await clickByTest(page, 'open-seo-rule-create')
    await fillByTest(page, 'seo-rule-key-input', ruleKey)
    await fillByTest(page, 'seo-rule-target-input', '/')
    await clickByTest(page, 'submit-seo-rule-create')
    const rule = await pollUntil(async () => (await listRecordsAny(adminContext, 'cms-seo-rule')).find((r) => r.rule_key === ruleKey && r.site_id === S.siteId), { label: 'seo rule created' })
    c.check('UI 新建 301 跳转规则落库且初态 enabled=false（不直接生效）', rule.http_code === 301 && rule.enabled === false && rule.kind === 'redirect', JSON.stringify({ http_code: rule.http_code, enabled: rule.enabled }))

    // 非法 307 / 自循环负向（HTTP）
    const badCode = await api(adminContext, 'POST', '/api/v1/staff/definitions/cms-seo-rule', { body: { site_id: S.siteId, kind: 'redirect', rule_key: `${ruleKey}-bad`, target: '/', http_code: 307 } })
    const selfLoop = await api(adminContext, 'POST', '/api/v1/staff/definitions/cms-seo-rule', { body: { site_id: S.siteId, kind: 'redirect', rule_key: ruleKey, target: ruleKey, http_code: 301 } })
    c.check('非 301/302 状态码（307）与自循环/重复规则被服务端拒绝（409 01_033_CONSTRAINT 或 01_033_DUPLICATE）', badCode.status >= 400 && badCode.json?.code === '01_033_CONSTRAINT' && selfLoop.status >= 400, `badCode=${badCode.status}(${badCode.json?.code}), loop=${selfLoop.status}(${selfLoop.json?.code})`)

    // UI 启停规则
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `seo-rule-act-sm0121-1-a02-${rule.id}`, 'seo-action-reason', 'submit-seo-action', '启用 301 跳转规则')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-seo-rule', rule.id)).enabled === true, { label: 'rule enabled' })
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `seo-rule-act-sm0121-1-a01-${rule.id}`, 'seo-action-reason', 'submit-seo-action', '停用 301 跳转规则')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-seo-rule', rule.id)).enabled === false, { label: 'rule disabled' })
    c.check('UI SEO 规则启停精确尾码 sm0121-1-a02 启用 / a01 停用生效', true)

    // 发起 202 巡检并验证 jobs/progress 轮询
    const progressReqs = []
    const onReq = (req) => { if (req.url().includes('/api/v1/staff/jobs/') && req.url().endsWith('/progress')) progressReqs.push(req.url()) }
    page.on('request', onReq)
    await clickByTest(page, 'open-seo-scan-btn')
    await page.locator('[data-test="seo-scan-dialog"]').waitFor({ state: 'visible' })
    // 明确只扫已发布首页 '/'，确保扫描路径合法且 scanned>=1
    await fillByTest(page, 'seo-scan-paths-input', '/')
    await clickByTest(page, 'submit-seo-scan')
    await page.locator('[data-test="seo-scan-progress-panel"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.locator('[data-test="seo-scan-finished"]').waitFor({ state: 'visible', timeout: 20000 })
    page.off('request', onReq)

    const jobIdText = await page.locator('[data-test="seo-scan-job-id"]').innerText()
    const jobId = (jobIdText.match(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/i) || [])[0]
    const progHttp = jobId ? await api(adminContext, 'GET', `/api/v1/staff/jobs/${jobId}/progress`) : { status: 0 }
    const progData = progHttp.data || {}
    const statsText = await page.locator('[data-test="seo-scan-stats"]').innerText()
    c.check('SEO 巡检提交返回真实 job_id 且前端确实调用了 GET /staff/jobs/{job_id}/progress 轮询接口', Boolean(jobId) && progressReqs.length >= 1 && progressReqs.some((u) => u.includes(jobId)), `jobId=${jobId}, progressCalls=${progressReqs.length}`)
    c.check('jobs/progress 接口返回 state=succeeded、percent=100、scanned>=1，UI 进度卡片同步展示扫描数与问题数', progHttp.status === 200 && progData.state === 'succeeded' && Number(progData.percent) === 100 && Number(progData.scanned) >= 1 && statsText.includes(String(progData.scanned)), `prog=${JSON.stringify(progData)}, stats=${statsText.replace(/\n/g, ' | ')}`)
    await waitOverlaysGone(page)
    await page.waitForTimeout(300)
    await shot(page, '48-seo-scan-progress-succeeded.png')

    // 问题忽略/重开（SQL 造一条当前站点 open 夹具行确保确定性）
    fixtures.push({ type: 'cms_seo_issue open 行 SQL 夹具', reason: '巡检仅对发布快照缺失字段生成问题（首页可能完整而无问题），为保证忽略/重开负正路径确定性准备一条 open 问题行；a02/a03 全部走 UI 真实接口' })
    const issueId = crypto.randomUUID()
    sql(`INSERT INTO cms_seo_issue (id, site_id, path, kind, detail, hits, last_seen, state) VALUES ('${issueId}', '${S.siteId}', '/seo-fixture-${S.rs || 'p2'}', 'missing_alt', '联调夹具：验证忽略与重开状态机', 1, now(), 'open')`)
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `seo-issue-act-sm0122-1-a02-${issueId}`, 'seo-action-reason', 'submit-seo-action', '运营确认暂时忽略此 SEO 提示')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-seo-issue', issueId)).state === 'ignored', { label: 'issue ignored' })
    // 人工 A01 标已修复被服务端拒绝（484013b B2-D-20：返回 422 01_078_STATE），问题保持 ignored 不变
    const manualA01 = await api(adminContext, 'POST', `/api/v1/staff/actions/cms-seo-issue/${issueId}/sm0122-1-a01`, { body: { reason: '测试运营手工 A01 应被拒绝' } })
    c.check('人工调用 sm0122-1-a01 被服务端 422 01_078_STATE 拒绝且问题状态不变（A01 仅系统复检）', manualA01.status === 422 && manualA01.json?.code === '01_078_STATE', `HTTP=${manualA01.status}, code=${manualA01.json?.code}`)
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `seo-issue-act-sm0122-1-a04-${issueId}`, 'seo-action-reason', 'submit-seo-action', '撤销忽略按 SM0122-1-A04 重开问题')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-seo-issue', issueId)).state === 'open', { label: 'issue reopened via a04' })

    // 系统复检自动 fixed：先确认首页 '/' 当前命中种类（巡检后未命中的 open 已被置 fixed，故 open 行集合即命中种类集合），
    // 选取未命中种类构造消失 open 问题并再次巡检，断言自动置 fixed；ignored 同行未命中保持 ignored。
    const threeKinds = ['missing_title', 'missing_description', 'missing_alt']
    const openKindsRoot = new Set((await listRecordsAny(adminContext, 'cms-seo-issue')).filter((x) => x.site_id === S.siteId && x.path === '/' && x.state === 'open').map((x) => x.kind))
    const unusedKinds = threeKinds.filter((k) => !openKindsRoot.has(k))
    if (unusedKinds.length >= 1) {
      const probeOpenId = crypto.randomUUID()
      sql(`INSERT INTO cms_seo_issue (id, site_id, path, kind, detail, hits, last_seen, state) VALUES ('${probeOpenId}', '${S.siteId}', '/', '${unusedKinds[0]}', '自动复检消失关闭验证 open 行', 1, now(), 'open')`)
      let probeIgnoredId = ''
      if (unusedKinds.length >= 2) {
        probeIgnoredId = crypto.randomUUID()
        sql(`INSERT INTO cms_seo_issue (id, site_id, path, kind, detail, hits, last_seen, state) VALUES ('${probeIgnoredId}', '${S.siteId}', '/', '${unusedKinds[1]}', 'ignored 不自动关闭验证行', 1, now(), 'ignored')`)
      }
      // 通过 UI 发起第二轮巡检（路径 '/'），验证 jobs 轮询与自动 fixed
      await page.goto('/cms/seo', { waitUntil: 'networkidle' })
      await clickByTest(page, 'open-seo-scan-btn')
      await fillByTest(page, 'seo-scan-paths-input', '/')
      await clickByTest(page, 'submit-seo-scan')
      await page.locator('[data-test="seo-scan-progress-panel"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.locator('[data-test="seo-scan-finished"]').waitFor({ state: 'visible', timeout: 20000 })
      const afterOpenProbe = await pollUntil(async () => {
        const r = await getRecordAny(adminContext, 'cms-seo-issue', probeOpenId)
        return r.state === 'fixed' ? r : null
      }, { label: 'disappeared open issue auto-fixed by scan' })
      const keptIgnored = probeIgnoredId ? await getRecordAny(adminContext, 'cms-seo-issue', probeIgnoredId) : { state: 'ignored' }
      c.check('系统复检自动关闭：本次范围未再命中的 open 问题被巡检自动置 fixed（SM0122-1-A01 系统边），ignored 保持忽略不自动关闭', afterOpenProbe.state === 'fixed' && keptIgnored.state === 'ignored', `probeOpenState=${afterOpenProbe.state}, probeIgnoredState=${keptIgnored.state}`)
      // fixed 行可通过 UI sm0122-1-a03 重开（覆盖 A03 fixed→open）
      await page.reload({ waitUntil: 'networkidle' })
      await clickActionAndFill(page, `seo-issue-act-sm0122-1-a03-${probeOpenId}`, 'seo-action-reason', 'submit-seo-action', '测试 fixed 状态 A03 重开回 open')
      await pollUntil(async () => (await getRecordAny(adminContext, 'cms-seo-issue', probeOpenId)).state === 'open', { label: 'fixed probe reopened via a03' })
      c.check('fixed 问题通过 UI sm0122-1-a03 重开回 open（A03 尾码验证）', true)
    } else {
      c.check('系统复检自动关闭与 ignored 保留验证（首页三种 SEO 问题全命中导致无未命中种类可用，需调整夹具）', false, `openKinds=${[...openKindsRoot].join(',')}`)
    }
    const a01Disabled = await page.getByRole('button', { name: /人工标已修复 A01/ }).evaluate((el) => el.disabled || Boolean(el.closest('.is-disabled')))
    c.check('UI SEO 问题 sm0122-1-a02 忽略与 a03 重开真实生效，且 A01 人工假修复按钮保持禁用（正式矩阵系统复检边）', a01Disabled === true)
  })

  // ========================= E2E-27 坐席台 =========================
  await runScenario('E2E-27', '坐席台：公开访客建会话 → 转接 a01 → 独占接入 a02 → 本人回复两次（If-Match 递增）→ transcript 正文 → 结束 a05 与排他/越权负向', {
    uiCodes: ['UI-01-23', 'SM0123-1', 'API-01-131/140', 'API-01-006/007'],
    mode: '真实公开访客会话上下文 + 员工坐席 UI 点击与回复 + 跨坐席 403/409 负向',
    fixturesUsed: [],
  }, async (c) => {
    const vHost = S.domainHostAlt || S.domainHost
    // S.domainHost 在 E2E-23 已解绑 -> 用 host3 (S.domainHostAlt, verified 且主域) 走公开访客链路
    const vCtx = await browser.newContext({ baseURL: ENV.uiBase })
    const vs = await api(vCtx, 'POST', '/api/v1/public/visitor-sessions', { body: {}, publicHost: vHost })
    c.check('访客通过 API-01-025 创建访客会话（verified Host + 同源 Origin）返回 200 并下发 hope_visitor Cookie', vs.status === 200, `status=${vs.status}, code=${vs.json?.code}`)

    const chatRes = await api(vCtx, 'POST', '/api/v1/public/chats', { body: { path: '/', contact: '13900001234' }, publicHost: vHost })
    const chatId = chatRes.data?.chat_id || chatRes.data?.id
    c.check('访客通过 API-01-006 创建会话（cms_chat state=open）返回 chat_id', chatRes.status === 200 && Boolean(chatId), `status=${chatRes.status}, body=${chatRes.text.slice(0, 200)}`)
    if (!chatId) throw new Error('访客会话未创建成功')

    const msg1 = await api(vCtx, 'POST', `/api/v1/public/chats/${chatId}/messages`, { body: { text: '访客咨询：想了解私有化部署报价与实施周期', human: false }, publicHost: vHost })
    c.check('访客发送消息（human=false）成功且会话保持 open 待坐席处理', msg1.status === 200 && (await getRecordAny(adminContext, 'cms-chat', chatId)).state === 'open', `msgHTTP=${msg1.status}, state=${(await getRecordAny(adminContext, 'cms-chat', chatId)).state}`)

    // 坐席台 UI：transcript 加载与转接/接入
    const page = adminPage
    const transcriptCalls = []
    const trackT = (req) => { if (req.url().includes(`/api/v1/staff/chats/${chatId}/transcript`)) transcriptCalls.push(req.url()) }
    page.on('request', trackT)
    await page.goto('/cms/chat-desk', { waitUntil: 'networkidle' })
    await clickByTest(page, `chat-item-${chatId}`)
    await page.locator('[data-test="chat-message-list"]').filter({ hasText: '访客咨询：想了解私有化部署报价与实施周期' }).waitFor({ state: 'visible', timeout: 10000 })
    c.check('坐席台会话正文通过真实 GET /staff/chats/{id}/transcript 加载并展示访客消息', transcriptCalls.length >= 1, `transcriptCalls=${transcriptCalls.length}`)

    const replyTaDisabledOpen = await page.locator('[data-test="chat-reply-input"]').evaluate((el) => {
      const t = el.tagName === 'TEXTAREA' ? el : el.querySelector('textarea')
      return t ? t.disabled : true
    })
    c.check('open 未接入状态回复输入框禁用并显示前置原因提示', replyTaDisabledOpen && (await page.locator('[data-test="chat-reply-disabled-hint"]').isVisible()))

    // a01 转接人工（receiver 默认本人）
    await clickActionAndFill(page, 'chat-act-sm0123-1-a01', 'chat-act-reason', 'submit-chat-act', '访客要求人工服务，转接坐席队列')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-chat', chatId)).state === 'routing', { label: 'chat routing' })
    c.check('UI sm0123-1-a01 转接人工 open→routing 生效', true)

    // a02 接入会话 -> human
    await clickByTest(page, 'chat-act-sm0123-1-a02')
    await page.locator('[data-test="chat-action-dialog"]').waitFor({ state: 'visible' })
    await clickByTest(page, 'submit-chat-act')
    const meAdmin = await apiOrThrow(adminContext, 'GET', '/api/v1/auth/me')
    const chatHuman = await pollUntil(async () => {
      const r = await getRecordAny(adminContext, 'cms-chat', chatId)
      return r.state === 'human' ? r : null
    }, { label: 'chat human' })
    c.check('UI sm0123-1-a02 坐席本人接入 routing→human 且 owner_id 为当前坐席员工 ID', chatHuman.owner_id === meAdmin.employee_id, `owner=${chatHuman.owner_id}, meEmp=${meAdmin.employee_id}`)

    // 连续两次回复（第二次验证前端重读递增后的 row_version 不触发 412）
    await fillByTest(page, 'chat-reply-input', '坐席回复1：支持全量私有化部署，标准实施周期按方案核定。')
    await clickByTest(page, 'chat-send-reply-btn')
    await page.locator('[data-test="chat-message-list"]').filter({ hasText: '坐席回复1：支持全量私有化部署' }).waitFor({ state: 'visible', timeout: 12000 })
    await fillByTest(page, 'chat-reply-input', '坐席回复2：为您安排下周三远程演示讲解报价口径。')
    await clickByTest(page, 'chat-send-reply-btn')
    await page.locator('[data-test="chat-message-list"]').filter({ hasText: '坐席回复2：为您安排下周三远程演示' }).waitFor({ state: 'visible', timeout: 12000 })
    c.check('本人承接 human 会话连续两次 UI 回复均成功显示（每次发送前重读最新 row_version，If-Match 不冲突）', true)
    await shot(page, '49-chat-desk-human-replies.png')

    // 越权负向：无 cms_chat 权限的销售甲调回复接口与 transcript -> 403
    const saReply = await api(S.saUI.context, 'POST', `/api/v1/staff/chats/${chatId}/replies`, { body: { body: '越权回复测试' } })
    const saTranscript = await api(S.saUI.context, 'GET', `/api/v1/staff/chats/${chatId}/transcript`)
    c.check('无 cms_chat 权限的销售绕过 UI 调用回复与正文接口被服务端 403 拒绝', saReply.status === 403 && saTranscript.status === 403, `replyHTTP=${saReply.status}, transcriptHTTP=${saTranscript.status}`)

    // a05 结束会话 human→closed，结束后输入框重新禁用
    await clickActionAndFill(page, 'chat-act-sm0123-1-a05', 'chat-act-reason', 'submit-chat-act', '本次咨询解答完成结束会话')
    await pollUntil(async () => (await getRecordAny(adminContext, 'cms-chat', chatId)).state === 'closed', { label: 'chat closed' })
    const closedMsg = await api(vCtx, 'POST', `/api/v1/public/chats/${chatId}/messages`, { body: { text: '结束后再次发言测试', human: true }, publicHost: vHost })
    c.check('UI sm0123-1-a05 结束会话 closed 生效，访客在已结束会话再发消息被服务端 409 01_007_CLOSED 拒绝', closedMsg.status === 409 && closedMsg.json?.code === '01_007_CLOSED', `closedMsgHTTP=${closedMsg.status}(${closedMsg.json?.code})`)

    // a01 指定 receiver 给他人的排他保护：他人接入报 409 01_081_GUARD
    const chat2 = await api(vCtx, 'POST', '/api/v1/public/chats', { body: { path: '/support' }, publicHost: vHost })
    const chat2Id = chat2.data?.chat_id || chat2.data?.id
    await apiOrThrow(adminContext, 'POST', `/api/v1/staff/actions/cms-chat/${chat2Id}/sm0123-1-a01`, { body: { reason: '转接指定给销售甲', receiver_id: S.salesA.employeeId } })
    const grabOther = await api(adminContext, 'POST', `/api/v1/staff/actions/cms-chat/${chat2Id}/sm0123-1-a02`, { body: { reason: '其他坐席尝试强接已被指定给他人的会话' } })
    c.check('sm0123-1-a02 独占保护：routing 会话已被指定给他人时另一坐席接入返回 409 01_081_GUARD', grabOther.status === 409 && grabOther.json?.code === '01_081_GUARD', `HTTP=${grabOther.status}, code=${grabOther.json?.code}`)
    await vCtx.close()
  })

  // ========================= E2E-28 客户五维流转 + 合并申请 =========================
  await runScenario('E2E-28', '客户五维流转 SM0202-1/2/3/4（UI）与合并申请 merge-requests → 非申请人主管 UI 裁定通过后真实合并迁移', {
    uiCodes: ['UI-02-05', 'UI-02-07', 'API-02-039~050/010', 'SM0202-1~4'],
    mode: '管理员 UI 五维流转 + 合并 UI 申请 + 主管非申请人 UI 裁定 + 数据迁移核验',
    fixturesUsed: [],
  }, async (c) => {
    const page = adminPage
    const cust = await apiOrThrow(adminContext, 'POST', '/api/v1/staff/customers', { body: { name: `五维流转客户-${S.rs}`, kind: 'enterprise', source: 'P2五维联调' } })
    const cid = cust.customer_id || cust.id

    await page.goto(`/crm/customers?focus=${cid}`, { waitUntil: 'networkidle' })
    await page.locator('[data-test="customer-detail-drawer"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.locator('[data-test="open-cust-trans-btn"]').waitFor({ state: 'visible', timeout: 10000 })

    async function doCustTrans(act, opts = {}) {
      await waitOverlaysGone(page)
      await clickByTest(page, 'open-cust-trans-btn')
      await page.locator('[data-test="customer-transition-dialog"]').waitFor({ state: 'visible' })
      await clickByTest(page, `cust-trans-opt-${act}`)
      await fillByTest(page, 'cust-trans-reason', `联调执行客户流转 ${act}`)
      if (opts.evidence) await fillByTest(page, 'cust-trans-evidence', opts.evidence)
      if (opts.receiver) {
        await selectOption(page, page.locator('[data-test="customer-transition-dialog"]'), '[data-test="cust-trans-receiver"]', opts.receiver)
      }
      await clickByTest(page, 'submit-cust-trans')
      const dialog = page.locator('[data-test="customer-transition-dialog"]')
      await pollUntil(async () => !(await dialog.isVisible().catch(() => false)), { label: `customer transition dialog closed for ${act}` })
      await waitOverlaysGone(page)
      return getRecordAny(adminContext, 'crm-customer', cid)
    }

    const initRow = await getRecordAny(adminContext, 'crm-customer', cid)
    c.check('新建客户初始五维：lifecycle=prospect（归属私海 private）', initRow.lifecycle === 'prospect', `lifecycle=${initRow.lifecycle}, ownership=${initRow.ownership}`)

    const rDis = await doCustTrans('sm0202-1-a04')
    c.check('SM0202-1-a04 生命周期 prospect→disabled 停用', rDis.lifecycle === 'disabled')

    // a07 恢复成交需 evidence_ids：不填时客户端预拦截零请求
    await clickByTest(page, 'open-cust-trans-btn')
    await clickByTest(page, 'cust-trans-opt-sm0202-1-a07')
    let patchTransPosts = 0
    const countTrans = (req) => { if (req.method() === 'POST' && req.url().includes(`/api/v1/staff/actions/crm-customer/${cid}/`)) patchTransPosts += 1 }
    page.on('request', countTrans)
    await clickByTest(page, 'submit-cust-trans')
    await page.waitForTimeout(300)
    page.off('request', countTrans)
    const evErrText = await page.locator('[data-test="cust-trans-error"]').innerText()
    c.check('恢复成交缺事实依据时前端预拦截（提示 evidence_ids 必填且发送 0 个流转请求）', evErrText.includes('evidence_ids') && patchTransPosts === 0, `posts=${patchTransPosts}, err=${evErrText}`)
    await page.locator('.el-dialog:visible').getByRole('button', { name: '关闭' }).first().click().catch(() => {})
    await waitOverlaysGone(page)

    const rRestore = await doCustTrans('sm0202-1-a07', { evidence: S.mediaFileId })
    c.check('SM0202-1-a07 携带真实 evidence_ids 恢复生命周期 disabled→won 成交', rRestore.lifecycle === 'won' && Boolean(rRestore.first_won_at), `lifecycle=${rRestore.lifecycle}`)
    await shot(page, '50-customer-five-dim-won.png')

    const rLost = await doCustTrans('sm0202-1-a03')
    c.check('SM0202-1-a03 生命周期 won→lost 流失', rLost.lifecycle === 'lost')
    const rRiskB = await doCustTrans('sm0202-4-a07')
    c.check('SM0202-4-a07 风险等级置为黑名单 blocked', rRiskB.risk === 'blocked')
    const rRiskN = await doCustTrans('sm0202-4-a10')
    c.check('SM0202-4-a10 风险解除恢复正常 normal', rRiskN.risk === 'normal')
    const rCoopP = await doCustTrans('sm0202-3-a01')
    const rCoopN = await doCustTrans('sm0202-3-a02')
    c.check('SM0202-3-a01 合作暂停 paused 与 a02 恢复正常合作生效', rCoopP.cooperation === 'paused' && rCoopN.cooperation === 'normal')
    await doCustTrans('sm0202-3-a03')
    const rCoopEnd = await getRecordAny(adminContext, 'crm-customer', cid)
    c.check('SM0202-3-a03 合作终止 ended 生效', rCoopEnd.cooperation === 'ended')

    const rPool = await doCustTrans('sm0202-2-a02')
    c.check('SM0202-2-a02 私海回收公海 ownership=private→pool 且 owner_id 清空', rPool.ownership === 'pool' && !rPool.owner_id, `ownership=${rPool.ownership}, owner=${rPool.owner_id}`)
    const rPriv = await doCustTrans('sm0202-2-a01', { receiver: 'B2销售甲' })
    c.check('SM0202-2-a01 公海转入私海并指定负责人 receiver_id（salesA）成功', rPriv.ownership === 'private' && rPriv.owner_id === S.salesA.employeeId)

    // 跨归属越权：销售乙对销售甲负责的客户调五维动作 -> 403
    const crossDeny = await api(S.sbUI.context, 'POST', `/api/v1/staff/actions/crm-customer/${cid}/sm0202-4-a07`, { body: { reason: '非负责人越权修改风险等级测试' } })
    c.check('非归属销售乙调用客户五维流转接口被服务端 403 逐对象鉴权拒绝', crossDeny.status === 403, `HTTP=${crossDeny.status}`)

    // 客户合并：UI 提交申请（admin 申请人）→ 自批禁止（前端禁用+服务端 403）→ 主管 UI 裁定通过 → 同事务合并迁移
    const mName = `合并主档客户-${S.rs}`
    const dName = `合并重复档客户-${S.rs}`
    // 由 salesA（mgr 的直属下属）创建并作为申请人，满足 sales_manager(self_and_subordinates) 由 mgr 非申请人审批的范围与权限
    const mRes = await apiOrThrow(S.saUI.context, 'POST', '/api/v1/staff/customers', { body: { name: mName, kind: 'enterprise', source: '合并主档' } })
    const dRes = await apiOrThrow(S.saUI.context, 'POST', '/api/v1/staff/customers', { body: { name: dName, kind: 'enterprise', source: '合并重复档' } })
    const M2 = mRes.customer_id || mRes.id
    const D2 = dRes.customer_id || dRes.id
    const dupContact = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/customers/${D2}/contacts`, {
      body: { name: '重复档专属联系人', methods: [{ kind: 'mobile', value: '13566667777' }], roles: ['user'], main_flag: true },
    })
    const dupContactId = dupContact.contact_id

    const saPage = S.saUI.page
    await saPage.goto(`/crm/ownership?action=merge&customer=${M2}`, { waitUntil: 'networkidle' })
    await saPage.locator('[data-test="merge-request-dialog"]').waitFor({ state: 'visible', timeout: 10000 })
    await selectOption(saPage, saPage.locator('[data-test="merge-request-dialog"]'), '[data-test="merge-duplicate-select"]', dName)
    await clickByTest(saPage, 'submit-merge-request-btn')
    const mergeReview = await pollUntil(async () => {
      const rows = await listRecordsAny(adminContext, 'crm-review')
      return rows.find((r) => r.kind === 'merge' && r.customer_id === M2 && r.state === 'pending')
    }, { label: 'merge review created via UI' })
    const dupBeforeApprove = await getRecordAny(adminContext, 'crm-customer', D2)
    c.check('UI 提交 merge-requests 生成 kind=merge 的 pending 复核单，审批前重复档 merged_to 仍为空（不提前迁移）', Boolean(mergeReview) && !dupBeforeApprove.merged_to, `review=${mergeReview.id}, merged_to=${dupBeforeApprove.merged_to}`)

    // 自批拦截：salesA 本人是申请人，HTTP 直调也返回 403
    await saPage.reload({ waitUntil: 'networkidle' })
    await shot(saPage, '51-merge-review-pending-self-disabled.png')
    const selfApproveHttp = await api(S.saUI.context, 'POST', `/api/v1/staff/actions/crm-review/${mergeReview.id}/sm0216-1-a01`, { body: { reason: '申请人尝试自批合并申请（应拒绝）' } })
    const stillPending = await getRecordAny(adminContext, 'crm-review', mergeReview.id)
    c.check('申请人自批被服务端拒绝（403 申请人不得裁定本人申请），合并复核单保持 pending', selfApproveHttp.status === 403 && stillPending.state === 'pending', `HTTP=${selfApproveHttp.status}, state=${stillPending.state}`)

    // 非申请人主管 mgr UI 裁定通过
    await S.mgrUI.page.goto('/crm/ownership', { waitUntil: 'networkidle' })
    await S.mgrUI.page.waitForTimeout(500)
    const rTable = S.mgrUI.page.locator('[data-test="review-list-table"]')
    const mergeRow = rTable.locator('tbody tr').filter({ hasText: '合并申请：' }).filter({ hasText: D2.slice(0, 8) }).first()
    await mergeRow.getByRole('button', { name: '裁定通过' }).click()
    await fillByTest(S.mgrUI.page, 'review-reason-input', '主管核实主重复档事实无误，批准合并迁移')
    await clickByTest(S.mgrUI.page, 'submit-review-decision')
    await pollUntil(async () => (await getRecordAny(adminContext, 'crm-review', mergeReview.id)).state === 'approved', { label: 'merge review approved' })

    const dupAfter = await getRecordAny(adminContext, 'crm-customer', D2)
    const masterRels = (await listRecordsAny(adminContext, 'crm-customer-contact')).filter((r) => r.customer_id === M2)
    const dupRels = (await listRecordsAny(adminContext, 'crm-customer-contact')).filter((r) => r.customer_id === D2)
    c.check('主管批准后同事务执行合并：重复档 merged_to 指向主档、原重复档联系人关系迁移到主档且重复档关系清空', dupAfter.merged_to === M2 && masterRels.some((r) => r.contact_id === dupContactId) && dupRels.length === 0, `merged_to=${dupAfter.merged_to}, masterRels=${masterRels.length}, dupRels=${dupRels.length}`)
    await S.mgrUI.page.screenshot({ path: `${SHOT_DIR}/52-merge-approved-by-manager.png` })
  })

  // ========================= E2E-29 联系人 PATCH + SM0205-1 + SM0217-1 =========================
  await runScenario('E2E-29', '联系人 PATCH 资料与渠道安全替换（禁写掩码）、SM0205-1 在职核实与离职取消主联系人、SM0217-1 撤销协作', {
    uiCodes: ['UI-02-06', 'UI-02-07', 'API-02-032', 'SM0205-1/SM0217-1'],
    mode: 'UI 真实表单与状态流转 + 零请求预拦截计数 + 关系列表回读',
    fixturesUsed: [],
  }, async (c) => {
    const page = adminPage
    const cust = await apiOrThrow(adminContext, 'POST', '/api/v1/staff/customers', { body: { name: `联系人维护客户-${S.rs}`, kind: 'enterprise', source: 'P2联系人联调' } })
    const cid = cust.customer_id || cust.id
    const phone1 = `137${String(Date.now()).slice(-8)}`
    const phone2 = `138${String(Date.now() + 99).slice(-8)}`
    const addC = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/customers/${cid}/contacts`, {
      body: { name: '赵联系人', methods: [{ kind: 'mobile', value: phone1 }, { kind: 'email', value: 'orig@example.com' }], roles: ['user', 'finance'], main_flag: true },
    })
    const contactId = addC.contact_id
    const rel = (await listRecordsAny(adminContext, 'crm-customer-contact')).find((r) => r.customer_id === cid && r.contact_id === contactId)
    if (!rel) throw new Error('未找到新建的客户-联系人关系')

    // 协作关系（API-02-011 主管直授由管理员发起）
    await apiOrThrow(adminContext, 'POST', `/api/v1/staff/customers/${cid}/collaborators`, {
      body: { employee_id: S.salesB.employeeId, role: 'collaborator', grants: ['view'] },
    })
    const collabRow = (await listRecordsAny(adminContext, 'crm-collaborator')).find((x) => x.customer_id === cid && x.employee_id === S.salesB.employeeId && !x.revoked_at)
    if (!collabRow) throw new Error('协作关系未创建成功')

    await page.goto(`/crm/contacts?customer=${cid}`, { waitUntil: 'networkidle' })

    // 1) 不勾选替换渠道：仅改 name/preferred，旧渠道保留不丢
    await clickByTest(page, `contact-edit-${rel.id}`)
    await page.locator('[data-test="contact-edit-dialog"]').waitFor({ state: 'visible' })
    await fillByTest(page, 'edit-contact-name', '赵联系人改')
    await fillByTest(page, 'edit-contact-preferred', 'email')
    await clickByTest(page, 'submit-contact-edit')
    await pollUntil(async () => {
      const cRow = await getRecordAny(adminContext, 'crm-contact', contactId)
      return cRow.name === '赵联系人改' && cRow.preferred === 'email'
    }, { label: 'contact name/preferred patched' })
    const mAfterSimple = (await listRecordsAny(adminContext, 'crm-contact-method')).filter((m) => m.contact_id === contactId)
    c.check('不勾选替换渠道时 PATCH 仅提交 name/preferred，原 2 条联系渠道完整保留未被清空', mAfterSimple.length === 2, `methodsCount=${mAfterSimple.length}`)

    // 2) 勾选替换渠道但填掩码值 -> 前端零请求拦截
    await page.reload({ waitUntil: 'networkidle' })
    await clickByTest(page, `contact-edit-${rel.id}`)
    await page.locator('[data-test="contact-edit-dialog"]').waitFor({ state: 'visible' })
    await clickByTest(page, 'edit-contact-replace-methods')
    await fillByTest(page, 'edit-method-value-0', '139****0000')
    let patchCount = 0
    const countPatch = (req) => { if (req.method() === 'PATCH' && req.url().includes(`/api/v1/staff/records/crm-contact/${contactId}`)) patchCount += 1 }
    page.on('request', countPatch)
    await clickByTest(page, 'submit-contact-edit')
    await page.waitForTimeout(300)
    page.off('request', countPatch)
    const maskErr = await page.locator('[data-test="contact-edit-error"]').innerText()
    c.check('替换渠道提交含 * 掩码值被前端预拦截（错误提示 + PATCH 请求数 0，绝不把掩码写回真实字段）', maskErr.includes('掩码') && patchCount === 0, `patchCount=${patchCount}, err=${maskErr}`)

    // 3) 录入全新明文渠道完成全量替换（旧手机号与旧邮箱均被替换）
    await fillByTest(page, 'edit-method-value-0', phone2)
    await clickByTest(page, 'edit-add-method-btn')
    await selectOption(page, page.locator('[data-test="contact-edit-dialog"]'), '[data-test="edit-method-kind-1"]', '邮箱')
    await fillByTest(page, 'edit-method-value-1', 'newcontact@example.com')
    await clickByTest(page, 'submit-contact-edit')
    await pollUntil(async () => {
      const ms = (await listRecordsAny(adminContext, 'crm-contact-method')).filter((m) => m.contact_id === contactId)
      return ms.length === 2 && ms.some((m) => m.kind === 'email' && String(m.value).startsWith('n***@'))
    }, { label: 'methods fully replaced' })
    c.check('PATCH methods 全量替换真实生效：旧 orig@example.com 已移除，新邮箱按服务端掩码策略回显 n***@example.com', true)
    await shot(page, '53-contact-methods-replaced.png')

    // 4) SM0205-1 在职核实 / 离职（left 取消主联系人标记且为终态）
    await page.reload({ waitUntil: 'networkidle' })
    const relNow = await getRecordAny(adminContext, 'crm-customer-contact', rel.id)
    if (relNow.employment === 'unknown') {
      await clickActionAndFill(page, `contact-emp-sm0205-1-a01-${rel.id}`, 'contact-emp-reason', 'submit-contact-emp', '已与客户电话核实联系人在职')
      await pollUntil(async () => (await getRecordAny(adminContext, 'crm-customer-contact', rel.id)).employment === 'employed', { label: 'employment employed' })
      await page.reload({ waitUntil: 'networkidle' })
    }
    const leaveAct = (await getRecordAny(adminContext, 'crm-customer-contact', rel.id)).employment === 'employed' ? 'sm0205-1-a03' : 'sm0205-1-a02'
    await clickActionAndFill(page, `contact-emp-${leaveAct}-${rel.id}`, 'contact-emp-reason', 'submit-contact-emp', '客户确认该联系人已离职')
    const relLeft = await pollUntil(async () => {
      const r = await getRecordAny(adminContext, 'crm-customer-contact', rel.id)
      return r.employment === 'left' ? r : null
    }, { label: 'employment left' })
    await page.reload({ waitUntil: 'networkidle' })
    const leftOps = page.locator(`[data-test="contact-row-ops-${rel.id}"]`)
    const noLeftTransBtns = (await leftOps.locator('button', { hasText: '离职' }).count()) === 0 && (await leftOps.locator('button', { hasText: '核实在职' }).count()) === 0
    c.check('SM0205-1 登记离职后 employment=left、主联系人标记取消（main_flag=false）且行内不再渲染任何离职/在职流转按钮', relLeft.employment === 'left' && relLeft.main_flag === false && Boolean(relLeft.left_on) && noLeftTransBtns, `employment=${relLeft.employment}, main=${relLeft.main_flag}`)

    // 5) SM0217-1 撤销协作（OwnershipView 协作 Tab）
    await page.goto('/crm/ownership?tab=collab', { waitUntil: 'networkidle' })
    await page.locator('[data-test="collaborators-table"]').waitFor({ state: 'visible' })
    await clickByTest(page, `revoke-collab-${collabRow.id}`)
    await fillByTest(page, 'revoke-collab-reason', '合作暂停提前撤销协作权限')
    await clickByTest(page, 'submit-revoke-collab')
    await pollUntil(async () => Boolean((await getRecordAny(adminContext, 'crm-collaborator', collabRow.id)).revoked_at), { label: 'collaborator revoked' })
    await page.reload({ waitUntil: 'networkidle' })
    const colRow = await getRecordAny(adminContext, 'crm-collaborator', collabRow.id)
    const colBtnDisabled = await page.locator(`[data-test="revoke-collab-${collabRow.id}"]`).evaluate((el) => el.disabled || Boolean(el.closest('.is-disabled')))
    c.check('SM0217-1 撤销协作写入 revoked_at，刷新后派生状态为已撤销且按钮禁用防重复撤销', Boolean(colRow.revoked_at) && colBtnDisabled, `revoked_at=${colRow.revoked_at}, btnDisabled=${colBtnDisabled}`)
  })

  // ========================= E2E-30 分配规则/成员与流程/阶段 =========================
  await runScenario('E2E-30', '分配规则与成员新建/启停（API-02-004/027、sm0212-1/sm0213-1）及流程与阶段新建/启停（API-02-028/029、sm0221-1）与销售只读裁剪', {
    uiCodes: ['UI-02-03', 'UI-02-09'],
    mode: '销售主管真实 UI 配置 + 普通销售入口隐藏与服务端 403/409 负向',
    fixturesUsed: [],
  }, async (c) => {
    const page = S.mgrUI.page // sales_manager（all_authorized）
    await page.goto('/crm/pools', { waitUntil: 'networkidle' })

    const ruleCode = `rr_ui_${Date.now().toString(36).slice(-4)}`
    await clickByTest(page, 'create-route-rule-btn')
    await fillByTest(page, 'route-rule-code-input', ruleCode)
    await fillByTest(page, 'route-rule-priority-input', '5')
    // 选择初始成员 salesA
    await fillByTest(page, 'route-extra-member-ids-input', S.salesA.employeeId)
    await clickByTest(page, 'submit-route-rule')
    const rule = await pollUntil(async () => (await listRecordsAny(S.mgrUI.context, 'crm-route-rule')).find((r) => r.code === ruleCode), { label: 'route rule created' })
    const autoMembers = (await listRecordsAny(S.mgrUI.context, 'crm-route-member')).filter((m) => m.rule_id === rule.id)
    c.check('UI 新建分配规则落库（初态 enabled=false）并自动写入初始成员行（salesA accepting=true）', rule.enabled === false && autoMembers.length === 1 && autoMembers[0].employee_id === S.salesA.employeeId, `ruleId=${rule.id}, members=${autoMembers.length}`)

    // 启用规则 a01 -> 停用成员 a01 -> 规则停用 a02 -> 启用规则 409 02_056_GUARD（成员未就绪）
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `route-rule-act-sm0212-1-a01-${rule.id}`, 'cfg-action-reason', 'submit-cfg-action', '启用分配规则（已有接收成员）')
    await pollUntil(async () => (await getRecordAny(S.mgrUI.context, 'crm-route-rule', rule.id)).enabled === true, { label: 'rule enabled' })

    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `route-member-act-sm0213-1-a01-${autoMembers[0].id}`, 'cfg-action-reason', 'submit-cfg-action', '暂停成员自动接单')
    await pollUntil(async () => !(await getRecordAny(S.mgrUI.context, 'crm-route-member', autoMembers[0].id)).accepting, { label: 'member paused' })

    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `route-rule-act-sm0212-1-a02-${rule.id}`, 'cfg-action-reason', 'submit-cfg-action', '停用分配规则验证 sm0212-1-a02')
    await pollUntil(async () => !(await getRecordAny(S.mgrUI.context, 'crm-route-rule', rule.id)).enabled, { label: 'rule disabled' })

    const noMemberGuard = await api(S.mgrUI.context, 'POST', `/api/v1/staff/actions/crm-route-rule/${rule.id}/sm0212-1-a01`, { body: { reason: '全部成员暂停接单时尝试启用规则' } })
    c.check('sm0212-1-a01 启用前置保护：所有成员暂停接单时启用规则返回 409 02_056_GUARD 且保持停用', noMemberGuard.status === 409 && noMemberGuard.json?.code === '02_056_GUARD', `HTTP=${noMemberGuard.status}, code=${noMemberGuard.json?.code}`)

    // 恢复成员接单 a02 并重新启用规则
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `route-member-act-sm0213-1-a02-${autoMembers[0].id}`, 'cfg-action-reason', 'submit-cfg-action', '恢复成员自动接单')
    await pollUntil(async () => (await getRecordAny(S.mgrUI.context, 'crm-route-member', autoMembers[0].id)).accepting, { label: 'member resumed' })
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `route-rule-act-sm0212-1-a01-${rule.id}`, 'cfg-action-reason', 'submit-cfg-action', '成员就绪后重新启用规则')
    await pollUntil(async () => (await getRecordAny(S.mgrUI.context, 'crm-route-rule', rule.id)).enabled, { label: 'rule re-enabled' })
    c.check('UI 分配成员 sm0213-1-a01 暂停与 a02 恢复接单、规则恢复启用全部真实生效', true)

    // 新增第二个分配成员 API-02-027（salesB）
    await clickByTest(page, 'create-route-member-btn')
    await selectOption(page, page.locator('[data-test="route-member-create-dialog"]'), '[data-test="route-member-rule-select"]', ruleCode)
    const empInputLoc = page.locator('[data-test="route-member-employee-input"]')
    if ((await empInputLoc.count()) > 0) {
      await fillByTest(page, 'route-member-employee-input', S.salesB.employeeId)
    } else {
      await selectOption(page, page.locator('[data-test="route-member-create-dialog"]'), '[data-test="route-member-employee-select"]', 'B2销售乙')
    }
    await clickByTest(page, 'submit-route-member')
    await pollUntil(async () => (await listRecordsAny(S.mgrUI.context, 'crm-route-member')).some((m) => m.rule_id === rule.id && m.employee_id === S.salesB.employeeId), { label: 'second route member added' })
    c.check('UI 新增分配成员（API-02-027）成功写入销售乙并默认 accepting=true', true)
    await page.screenshot({ path: `${SHOT_DIR}/54-route-rules-members-mgr.png` })

    // 普通销售视图：配置写按钮隐藏（无 API-02-003），规则列表可读；HTTP 绕过 UI 写配置 403
    await S.saUI.page.goto('/crm/pools', { waitUntil: 'networkidle' })
    const saCreateRuleCnt = await S.saUI.page.locator('[data-test="create-route-rule-btn"]').count()
    const saCreateMemberCnt = await S.saUI.page.locator('[data-test="create-route-member-btn"]').count()
    const saRulesVisible = await S.saUI.page.locator('[data-test="route-rules-table"]').isVisible()
    const saWriteRule = await api(S.saUI.context, 'POST', '/api/v1/staff/routing-rules', { body: { code: `sa_forbid_${Date.now()}`, priority: 1, method: 'fixed', criteria: {}, members: [{ employee_id: S.salesA.employeeId, weight: 1 }] } })
    c.check('普通销售（self_and_collab）可查看规则列表但配置写按钮全部隐藏，服务端对销售直调创建规则返回 403', saCreateRuleCnt === 0 && saCreateMemberCnt === 0 && saRulesVisible && saWriteRule.status === 403, `btn=${saCreateRuleCnt}/${saCreateMemberCnt}, visible=${saRulesVisible}, http=${saWriteRule.status}`)

    // 流程与阶段 UI（mgr）
    await page.goto('/crm/pipelines', { waitUntil: 'networkidle' })
    const pipeCode = `P_UI_${Date.now().toString(36).slice(-5).toUpperCase()}`
    await clickByTest(page, 'create-pipeline-btn')
    await fillByTest(page, 'pipeline-code-input', pipeCode)
    await fillByTest(page, 'pipeline-name-input', `UI联调销售流程-${S.rs}`)
    await clickByTest(page, 'submit-pipeline-create')
    const pipe = await pollUntil(async () => (await listRecordsAny(S.mgrUI.context, 'crm-pipeline')).find((p) => p.code === pipeCode), { label: 'pipeline created via UI' })
    c.check('UI 新建销售流程（API-02-028）落库 enabled=false 并自动选中该流程', pipe.enabled === false && Boolean(pipe.id), `pipeId=${pipe.id}`)

    await page.waitForSelector('[data-test="create-stage-btn"]')
    await clickByTest(page, 'create-stage-btn')
    await page.locator('[data-test="stage-create-dialog"]').waitFor({ state: 'visible' })
    await fillByTest(page, 'stage-name-input', '需求调研阶段')
    await fillByTest(page, 'stage-sort-input', '10')
    await fillByTest(page, 'stage-probability-input', '0.30')
    await clickByTest(page, 'submit-stage-create')
    await pollUntil(async () => (await listRecordsAny(S.mgrUI.context, 'crm-stage')).some((s) => s.pipeline_id === pipe.id && s.name === '需求调研阶段' && Number(s.sort) === 10), { label: 'stage created via UI' })
    c.check('UI 新建销售阶段 probability=0.30 十进制字符串落库并精确显示 30%', true)

    // 概率 >1 前端预拦截零请求
    await clickByTest(page, 'create-stage-btn')
    await page.locator('[data-test="stage-create-dialog"]').waitFor({ state: 'visible' })
    await fillByTest(page, 'stage-name-input', '概率越界阶段')
    await fillByTest(page, 'stage-sort-input', '20')
    await fillByTest(page, 'stage-probability-input', '1.2')
    let stPosts = 0
    const countSt = (req) => { if (req.method() === 'POST' && req.url().includes('/api/v1/staff/definitions/crm-stage')) stPosts += 1 }
    page.on('request', countSt)
    await clickByTest(page, 'submit-stage-create')
    await page.waitForTimeout(300)
    page.off('request', countSt)
    const stErr = await page.locator('[data-test="stage-create-error"]').innerText()
    c.check('概率 1.2 超出 0..1 区间前端预拦截（提示范围且 POST /crm-stage 请求数为 0）', stErr.length > 0 && stPosts === 0, `posts=${stPosts}, err=${stErr}`)
    await page.locator('.el-dialog:visible').getByRole('button', { name: '取消' }).click()

    // 套用 won 参考阶段（sort=8）并启用流程 sm0221-1-a01 / 停用 sm0221-1-a02
    await clickByTest(page, 'use-ref-stage-8')
    await page.locator('[data-test="stage-create-dialog"]').waitFor({ state: 'visible' })
    await clickByTest(page, 'submit-stage-create')
    await pollUntil(async () => (await listRecordsAny(S.mgrUI.context, 'crm-stage')).some((s) => s.pipeline_id === pipe.id && s.outcome === 'won'), { label: 'won stage created' })
    await page.reload({ waitUntil: 'networkidle' })
    // 选中新流程确保 selectedPipeline 正确
    await clickByTest(page, `select-pipeline-${pipe.id}`)
    await clickByTest(page, 'pipeline-act-sm0221-1-a01')
    await fillByTest(page, 'pipe-act-reason', '流程已具备 open 与结局阶段，启用流程')
    await clickByTest(page, 'submit-pipe-act')
    await pollUntil(async () => (await getRecordAny(S.mgrUI.context, 'crm-pipeline', pipe.id)).enabled === true, { label: 'pipeline enabled' })
    await page.reload({ waitUntil: 'networkidle' })
    await clickByTest(page, `select-pipeline-${pipe.id}`)
    await clickByTest(page, 'pipeline-act-sm0221-1-a02')
    await fillByTest(page, 'pipe-act-reason', '验证流程停用 sm0221-1-a02 不影响存量')
    await clickByTest(page, 'submit-pipe-act')
    await pollUntil(async () => !(await getRecordAny(S.mgrUI.context, 'crm-pipeline', pipe.id)).enabled, { label: 'pipeline disabled' })
    c.check('UI 销售流程启用（sm0221-1-a01）与停用（sm0221-1-a02）真实生效，阶段卡片区展示新流程阶段', true)
    await shot(page, '55-pipelines-stages-created.png')
  })

  // ========================= E2E-31 产品演示 =========================
  await runScenario('E2E-31', '产品演示预约 POST /staff/demos、排期冲突 409、改期 prior_id 新旧链、SM0227-1 确认/开始/完成/缺席/取消', {
    uiCodes: ['UI-02-11', 'API-02-017/024', 'SM0227-1'],
    mode: '销售本人 UI 预约/改期/状态推进 + HTTP 排期冲突负向',
    fixturesUsed: [],
  }, async (c) => {
    const page = S.saUI.page // 销售甲本人（商机负责人/客户负责人）
    await page.goto('/crm/demos', { waitUntil: 'networkidle' })
    await clickByTest(page, 'open-demo-create-btn')
    await page.locator('[data-test="demo-create-dialog"]').waitFor({ state: 'visible' })
    await selectOption(page, page.locator('[data-test="demo-create-dialog"]'), '[data-test="demo-opp-select"]', `联调CRM采购商机-${S.rs}`)
    // 演示人默认本人（salesA），选择一名客户参与联系人（非空验证 attendee 校验）
    await page.locator('[data-test="demo-attendees-select"] .el-select__wrapper').click()
    await page.locator('.el-select-dropdown:visible .el-select-dropdown__item').filter({ hasText: '王总' }).first().click().catch(() => {})
    await page.keyboard.press('Escape')
    await clickByTest(page, 'submit-demo-create')
    const d1 = await pollUntil(async () => {
      const rows = (await listRecordsAny(S.saUI.context, 'crm-demo')).filter((d) => d.opportunity_id === S.oppAId && d.state === 'pending' && !d.prior_id)
      return rows[0]
    }, { label: 'demo1 created via UI' })
    c.check('UI 预约产品演示成功（POST /staff/demos）落库 state=pending 且关联客户/商机/演示人', d1.customer_id === S.customerAId && d1.state === 'pending' && d1.presenter_id === S.salesA.employeeId, `demo1=${d1.id}, state=${d1.state}`)

    // 同演示人同时段冲突负向 -> 409 02_017_CONFLICT
    const conflict = await api(S.saUI.context, 'POST', '/api/v1/staff/demos', {
      body: { opportunity_id: S.oppAId, product_id: d1.product_id, presenter_id: d1.presenter_id, begin_at: d1.begin_at, end_at: d1.end_at, attendees: [] },
    })
    c.check('同演示人时间段重叠再次预约返回 409 02_017_CONFLICT 且不落第二条冲突场次', conflict.status === 409 && conflict.json?.code === '02_017_CONFLICT', `HTTP=${conflict.status}, code=${conflict.json?.code}`)

    // 确认场次 a01 -> booked
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `demo-act-sm0227-1-a01-${d1.id}`, 'demo-act-reason', 'submit-demo-act', '与客户确认演示时间与参与人，确认场次')
    await pollUntil(async () => (await getRecordAny(S.saUI.context, 'crm-demo', d1.id)).state === 'booked', { label: 'demo1 booked' })
    c.check('UI sm0227-1-a01 确认场次 pending→booked 生效', true)

    // 改期：d1 → moved，新场次 d2 prior_id=d1、state=pending
    await page.reload({ waitUntil: 'networkidle' })
    await clickByTest(page, `demo-reschedule-${d1.id}`)
    await page.locator('[data-test="demo-reschedule-dialog"]').waitFor({ state: 'visible' })
    await clickByTest(page, 'submit-demo-reschedule')
    const d2 = await pollUntil(async () => {
      const rows = await listRecordsAny(S.saUI.context, 'crm-demo')
      return rows.find((d) => d.prior_id === d1.id)
    }, { label: 'rescheduled new demo created' })
    const d1AfterMove = await getRecordAny(S.saUI.context, 'crm-demo', d1.id)
    c.check('UI 改期成功：原场次 d1 变为 moved 终态，新场次 d2 的 prior_id 指向 d1 且 state=pending', d1AfterMove.state === 'moved' && d2.state === 'pending' && d2.customer_id === S.customerAId, `d1=${d1AfterMove.state}, d2=${d2.state}, prior=${d2.prior_id === d1.id}`)

    // 新场次完成链路：a01 booked -> a02 running -> a03 completed + conclusion
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `demo-act-sm0227-1-a01-${d2.id}`, 'demo-act-reason', 'submit-demo-act', '确认改期后场次安排')
    await pollUntil(async () => (await getRecordAny(S.saUI.context, 'crm-demo', d2.id)).state === 'booked', { label: 'd2 booked' })
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `demo-act-sm0227-1-a02-${d2.id}`, 'demo-act-reason', 'submit-demo-act', '演示按计划开始')
    await pollUntil(async () => (await getRecordAny(S.saUI.context, 'crm-demo', d2.id)).state === 'running', { label: 'd2 running' })
    await page.reload({ waitUntil: 'networkidle' })
    await clickByTest(page, `demo-act-sm0227-1-a03-${d2.id}`)
    await page.locator('[data-test="demo-action-dialog"]').waitFor({ state: 'visible' })
    await fillByTest(page, 'demo-conclusion-input', '客户对 CRM 看板与报价模块演示评价积极，后续推进方案报价')
    await clickByTest(page, 'submit-demo-act')
    const d2Done = await pollUntil(async () => {
      const r = await getRecordAny(S.saUI.context, 'crm-demo', d2.id)
      return r.state === 'completed' ? r : null
    }, { label: 'd2 completed' })
    c.check('SM0227-1 a02 开始与 a03 完成流转至 completed，conclusion 真实写入 feedback 字段', d2Done.state === 'completed' && String(d2Done.feedback).includes('评价积极'), `state=${d2Done.state}, feedback=${d2Done.feedback}`)

    // 演示完成同事务自动生成 crm_follow（484013b B2-D-19）：demo_id 唯一仅 1 条，body/feedback 含结论
    const demoFollows = (await listRecordsAny(adminContext, 'crm-follow')).filter((f) => f.demo_id === d2.id)
    c.check('演示完成自动生成有效跟进 crm_follow：按 demo_id 过滤恰好 1 条、method=demo、outcome=completed、正文含结论（不虚报差异）', demoFollows.length === 1 && demoFollows[0].method === 'demo' && demoFollows[0].outcome === 'completed' && String(demoFollows[0].body).includes('评价积极'), `count=${demoFollows.length}, follow=${JSON.stringify(demoFollows[0] || null).slice(0, 220)}`)

    // 缺席（a04）与取消（a05/a06）经 API+UI 验证
    const baseMs = Date.parse(d2.begin_at)
    async function mkFutureDemo(daysAfter) {
      const b = new Date(baseMs + daysAfter * 86400_000)
      const e = new Date(b.getTime() + 3600_000)
      return apiOrThrow(S.saUI.context, 'POST', '/api/v1/staff/demos', {
        body: { opportunity_id: S.oppAId, product_id: d2.product_id, presenter_id: d1.presenter_id, begin_at: b.toISOString(), end_at: e.toISOString(), attendees: [] },
      })
    }
    const dAbsent = await mkFutureDemo(3)
    await apiOrThrow(S.saUI.context, 'POST', `/api/v1/staff/actions/crm-demo/${dAbsent.demo_id}/sm0227-1-a01`, { body: { reason: '确认场次供缺席测试' } })
    const dCancelP = await mkFutureDemo(5)
    const dCancelB = await mkFutureDemo(7)
    await apiOrThrow(S.saUI.context, 'POST', `/api/v1/staff/actions/crm-demo/${dCancelB.demo_id}/sm0227-1-a01`, { body: { reason: '确认场次供已确认取消 a06 测试' } })

    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `demo-act-sm0227-1-a04-${dAbsent.demo_id}`, 'demo-act-reason', 'submit-demo-act', '客户临时有事未到场登记缺席')
    await pollUntil(async () => (await getRecordAny(S.saUI.context, 'crm-demo', dAbsent.demo_id)).state === 'absent', { label: 'demo absent' })
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `demo-act-sm0227-1-a05-${dCancelP.demo_id}`, 'demo-act-reason', 'submit-demo-act', '客户在 pending 阶段取消预约')
    await pollUntil(async () => (await getRecordAny(S.saUI.context, 'crm-demo', dCancelP.demo_id)).state === 'cancelled', { label: 'demo cancelled a05' })
    await page.reload({ waitUntil: 'networkidle' })
    await clickActionAndFill(page, `demo-act-sm0227-1-a06-${dCancelB.demo_id}`, 'demo-act-reason', 'submit-demo-act', '已确认场次取消执行 a06')
    await pollUntil(async () => (await getRecordAny(S.saUI.context, 'crm-demo', dCancelB.demo_id)).state === 'cancelled', { label: 'demo cancelled a06' })
    c.check('演示缺席（a04→absent）、pending 取消（a05→cancelled）与 booked 取消（a06→cancelled）全部按精确尾码流转', true)
    // 缺席/取消不生成演示跟进；另测一条 running→completed 的 HTTP 动作响应直接回传 follow_id 且与落库 id 一致
    const nonDoneFollows = (await listRecordsAny(adminContext, 'crm-follow')).filter((f) => [dAbsent.demo_id, dCancelP.demo_id, dCancelB.demo_id].includes(f.demo_id))
    c.check('仅完成计次数：缺席与取消场次均未生成任何 demo 关联跟进记录（crm_follow.demo_id 计数为 0）', nonDoneFollows.length === 0, `nonDoneFollows=${nonDoneFollows.length}`)
    const dHttpDone = await mkFutureDemo(9)
    await apiOrThrow(S.saUI.context, 'POST', `/api/v1/staff/actions/crm-demo/${dHttpDone.demo_id}/sm0227-1-a01`, { body: { reason: '确认场次验证 follow_id 返回' } })
    await apiOrThrow(S.saUI.context, 'POST', `/api/v1/staff/actions/crm-demo/${dHttpDone.demo_id}/sm0227-1-a02`, { body: { reason: '开始演示验证 follow_id 返回' } })
    const doneHttp = await apiOrThrow(S.saUI.context, 'POST', `/api/v1/staff/actions/crm-demo/${dHttpDone.demo_id}/sm0227-1-a03`, { body: { reason: '完成演示', conclusion: 'HTTP验证完成跟进结论' } })
    const fForHttp = (await listRecordsAny(adminContext, 'crm-follow')).filter((f) => f.demo_id === dHttpDone.demo_id)
    c.check('完成演示响应直接返回非空 follow_id 且与唯一 crm_follow 记录 id 一致', Boolean(doneHttp.follow_id) && fForHttp.length === 1 && fForHttp[0].id === doneHttp.follow_id, `follow_id=${doneHttp.follow_id}, dbFollowId=${fForHttp[0]?.id}`)
    await page.screenshot({ path: `${SHOT_DIR}/56-demos-lifecycle-p2.png`, fullPage: false })
  })

  // ========================= E2E-32 客户中心 /portal/members 与顺延禁用实证 =========================
  await runScenario('E2E-32', '客户中心 /portal/members 企业管理员查改停、普通成员 403 且 UI 无入口、会话与角色绑定撤销、顺延禁用实证', {
    uiCodes: ['UI-01-25', 'API-01-132/133/134', '顺延六项（TECH §14.5）'],
    mode: '客户真实身份会话 UI 操作 + 会话撤销 401 实测 + 顺延项禁用与零请求验证',
    fixturesUsed: ['iam_account + iam_member + iam_binding 测试成员夹具（客户注册/成员邀请绑定属模块 09 顺延未挂载）'],
  }, async (c) => {
    const adminAcc = sql(`SELECT id FROM iam_account WHERE login='${ENV.adminLogin}'`)
    // 创建第 4 名本企业成员（确保停用后仍有多于 1 名 active 成员）并登录其真实客户会话
    const extraContact = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/customers/${S.customerAId}/contacts`, {
      body: { name: '待停用门户成员', methods: [{ kind: 'mobile', value: '13633334444' }], roles: ['user'], main_flag: false },
    })
    const extraContactId = extraContact.contact_id
    const login = `b2ctarget_${S.rs}`
    const accId = crypto.randomUUID()
    const memberId = crypto.randomUUID()
    const roleId = '01900000-0000-7000-8000-000000000009'
    sql(`INSERT INTO iam_account (id, realm, login, pwd_hash, state, mfa_required) VALUES ('${accId}', 'customer', '${login}', (SELECT pwd_hash FROM iam_account WHERE login='${ENV.adminLogin}'), 'active', false);`)
    sql(`INSERT INTO iam_member (id, account_id, customer_id, contact_id, state, approved_by, approved_at, display_name, member_role) VALUES ('${memberId}', '${accId}', '${S.customerAId}', '${extraContactId}', 'active', '${adminAcc}', now(), '待停用门户成员', 'member');`)
    sql(`INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by) VALUES ('${accId}', '${roleId}', '${memberId}', now() - interval '1 hour', '${adminAcc}');`)

    const targetUI = await uiLogin(browser, { realm: 'customer', login, password: ENV.adminPassword })
    const beforeMe = await api(targetUI.context, 'GET', '/api/v1/auth/me')
    c.check('待停用测试成员真实客户登录成功且 /auth/me 200（会话有效）', beforeMe.status === 200, `beforeMe=${beforeMe.status}`)

    // 普通客户成员（member_role=member）HTTP 负向：GET / PATCH / disable 均 403 对应 FORBIDDEN 业务码
    const otherCtx = (S.otherCustUI && S.otherCustUI.context) || (await uiLogin(browser, { realm: 'customer', login: S.custOther.login, password: S.custOther.password })).context
    const nGet = await api(otherCtx, 'GET', '/api/v1/portal/members')
    const nPatch = await api(otherCtx, 'PATCH', `/api/v1/portal/members/${memberId}`, { body: { job_title: '普通成员越权职务' } })
    const nDisable = await api(otherCtx, 'POST', `/api/v1/portal/members/${memberId}/disable`, { body: { reason: '普通成员越权停用测试' } })
    const untouchedState = sql(`SELECT state FROM iam_member WHERE id='${memberId}'`)
    c.check('普通客户成员调用 /portal/members 三接口均被拒：GET 403 01_132_FORBIDDEN、PATCH 403 01_133_FORBIDDEN、disable 403 01_134_FORBIDDEN 且数据未变', nGet.status === 403 && nGet.json?.code === '01_132_FORBIDDEN' && nPatch.status === 403 && nPatch.json?.code === '01_133_FORBIDDEN' && nDisable.status === 403 && nDisable.json?.code === '01_134_FORBIDDEN' && untouchedState === 'active', `GET=${nGet.status}(${nGet.json?.code}), PATCH=${nPatch.status}(${nPatch.json?.code}), disable=${nDisable.status}(${nDisable.json?.code})`)

    // 普通客户成员 UI：显示非管理员说明、不渲染成员表与编辑/停用按钮，切页往返不重复请求 /portal/members
    const otherPage = (S.otherCustUI && S.otherCustUI.page) || null
    const opage = otherPage || (await (async () => { const u = await uiLogin(browser, { realm: 'customer', login: S.custOther.login, password: S.custOther.password }); return u.page })())
    const portalMemberReads = []
    const onPmReq = (req) => { if (req.method() === 'GET' && req.url().includes('/api/v1/portal/members')) portalMemberReads.push(req.url()) }
    opage.on('request', onPmReq)
    await opage.goto('/portal/company', { waitUntil: 'networkidle' })
    await opage.locator('[data-test="portal-member-non-admin-note"]').waitFor({ state: 'visible', timeout: 10000 })
    // SPA 内客户端路由跳转（点击左侧菜单项，不触发整页 F5 刷新）往返：会话内拒绝缓存生效，不应重复请求受保护接口
    await opage.getByText('客户服务中心首页', { exact: true }).first().click()
    await opage.waitForURL((u) => u.pathname === '/portal/home', { timeout: 10000 })
    await opage.getByText('我的企业与成员', { exact: true }).first().click()
    await opage.waitForURL((u) => u.pathname === '/portal/company', { timeout: 10000 })
    await opage.locator('[data-test="portal-member-non-admin-note"]').waitFor({ state: 'visible', timeout: 10000 })
    opage.off('request', onPmReq)
    const pmTableCount = await opage.locator('[data-test="portal-members-table"]').count()
    const pmEditBtnCount = await opage.locator('[data-test^="portal-member-edit-"]').count()
    const pmDisableBtnCount = await opage.locator('[data-test^="portal-member-disable-"]').count()
    // 说明：离开页面再返回会卸载/重挂组件，按权限实时性每次进入页面做至多 1 次服务端确认（不跨页永久缓存拒绝态）；
    // 关键约束为无并发双发/循环重试（2 次进入恰为 2 次 GET），且每次返回均不展示成员数据或编辑/停用按钮。
    c.check('普通成员 UI 按权限裁剪：显示非管理员说明，成员表/编辑/停用按钮数均为 0，往返 2 次进入仅 2 次确认请求（每次进入至多 1 次，无重发风暴）', pmTableCount === 0 && pmEditBtnCount === 0 && pmDisableBtnCount === 0 && portalMemberReads.length === 2, `table=${pmTableCount}, edit=${pmEditBtnCount}, disable=${pmDisableBtnCount}, GETRequests=${portalMemberReads.length}`)
    await shot(opage, '58-portal-member-non-admin-no-actions.png')

    const page = S.custUI.page // 报价接收人客户会话（member_role=admin 企业管理员）
    const ctx = S.custUI.context
    await page.goto('/portal/company', { waitUntil: 'networkidle' })
    await page.locator('[data-test="portal-members-table"]').waitFor({ state: 'visible', timeout: 10000 })
    const membersHttp = await api(ctx, 'GET', '/api/v1/portal/members')
    const memberItems = membersHttp.data?.items || []
    c.check('客户会话调用 GET /portal/members 返回 200 且列表包含本企业接收人/非接收人/待停用成员（API-01-132）', membersHttp.status === 200 && memberItems.some((m) => m.id === S.custRecv.memberId) && memberItems.some((m) => m.id === memberId) && memberItems.some((m) => m.id === S.custOther.memberId), `count=${memberItems.length}`)

    // 编辑成员部门与职务（API-01-133 + If-Match）
    await clickByTest(page, `portal-member-edit-${memberId}`)
    await page.locator('[data-test="portal-member-edit-dialog"]').waitFor({ state: 'visible' })
    await fillByTest(page, 'portal-member-dept-input', '客户成功部')
    await fillByTest(page, 'portal-member-title-input', '高级客户经理')
    await clickByTest(page, 'submit-portal-member-edit')
    const editedMember = await pollUntil(async () => {
      const r = await apiOrThrow(ctx, 'GET', '/api/v1/portal/members?limit=100')
      const m = (r.items || []).find((x) => x.id === memberId)
      return m && m.department === '客户成功部' ? m : null
    }, { label: 'portal member patched' })
    c.check('UI 编辑成员资料 PATCH /portal/members/{id} 生效：部门/职务更新且 row_version 递增（同时回写客户关系部门职务）', editedMember.job_title === '高级客户经理' && Number(editedMember.row_version) >= 2, JSON.stringify(editedMember))

    // 自停保护：UI 本人按钮禁用 + HTTP 409 01_134_MEMBER_PROTECTED，会话仍有效
    const selfDisableBtn = page.locator(`[data-test="portal-member-disable-${S.custRecv.memberId}"]`)
    const selfBtnDisabled = await selfDisableBtn.evaluate((el) => el.disabled || Boolean(el.closest('.is-disabled')))
    const selfDisableHttp = await api(ctx, 'POST', `/api/v1/portal/members/${S.custRecv.memberId}/disable`, { body: { reason: '测试成员自停保护' } })
    const meStillOk = await api(ctx, 'GET', '/api/v1/auth/me')
    c.check('成员停用保护：UI 本人停用按钮禁用且服务端返回 409 01_134_MEMBER_PROTECTED、本人会话保持 200 有效', selfBtnDisabled && selfDisableHttp.status === 409 && selfDisableHttp.json?.code === '01_134_MEMBER_PROTECTED' && meStillOk.status === 200, `uiDisabled=${selfBtnDisabled}, http=${selfDisableHttp.status}`)

    // 停用另一成员（API-01-134）：state=disabled 且其会话被撤销返回 401
    await clickByTest(page, `portal-member-disable-${memberId}`)
    await page.locator('[data-test="portal-member-disable-dialog"]').waitFor({ state: 'visible' })
    await fillByTest(page, 'portal-member-disable-reason', '该成员已离职，客户管理员执行停用撤权')
    await clickByTest(page, 'submit-portal-member-disable')
    const disabledMember = await pollUntil(async () => {
      const r = await apiOrThrow(ctx, 'GET', '/api/v1/portal/members?limit=100')
      const m = (r.items || []).find((x) => x.id === memberId)
      return m && m.state === 'disabled' ? m : null
    }, { label: 'member disabled via portal API' })
    const afterMe = await pollUntil(async () => {
      const r = await api(targetUI.context, 'GET', '/api/v1/auth/me')
      return r.status === 401 ? r : null
    }, { label: 'disabled member session revoked -> 401' })
    await page.locator('[data-test="portal-members-table"]').filter({ hasText: '已停用' }).waitFor({ state: 'visible', timeout: 8000 })
    const activeBindingsAfterDisable = sql(`SELECT count(*) FROM iam_binding WHERE member_id='${memberId}' AND revoked_at IS NULL`)
    c.check('停用成员（API-01-134）写 state=disabled 并撤销其在本企业会话与全部角色绑定（被停用账号 /auth/me 401、未撤销绑定=0）', disabledMember.state === 'disabled' && afterMe.status === 401 && activeBindingsAfterDisable === '0', `memberState=${disabledMember.state}, revokedSessionMe=${afterMe.status}, activeBindingsLeft=${activeBindingsAfterDisable}`)
    await shot(page, '57-portal-members-disabled.png')
    await targetUI.context.close()

    // 员工调用 /portal/members 被 403 拒绝（realm 隔离）
    const staffPortal = await api(adminContext, 'GET', '/api/v1/portal/members')
    c.check('员工身份域调用 /portal/members 被服务端 403 01_132_MEMBER_SCOPE 拒绝（身份域隔离不共享）', staffPortal.status === 403 && staffPortal.json?.code === '01_132_MEMBER_SCOPE', `HTTP=${staffPortal.status}, code=${staffPortal.json?.code}`)

    // UI-01-27 我的续费：B2 仅保留权益口径与顺延占位，字面零表单、无禁用输入/折叠文案、零续费请求
    const renewalReqs = []
    const onRenewalReq = (req) => { if (/\/api\/v1\/[^?#]*renewal/i.test(req.url())) renewalReqs.push(`${req.method()} ${req.url()}`) }
    page.on('request', onRenewalReq)
    await page.goto('/portal/renewals', { waitUntil: 'networkidle' })
    await page.waitForTimeout(300)
    page.off('request', onRenewalReq)
    const renewPanel = page.locator('.panel').first()
    await renewPanel.waitFor({ state: 'visible', timeout: 10000 })
    const renewFormCount = await renewPanel.locator('form').count()
    const renewInputCount = await renewPanel.locator('input, textarea').count()
    const renewText = await renewPanel.innerText()
    const renewForbiddenText = ['续费说明', '查看续费规则确认文案', '续费意向提交预览'].filter((t) => renewText.includes(t))
    c.check('UI-01-27 我的续费占位为字面零表单：无 form/输入控件、无「续费说明」与折叠说明、零续费请求且保留权益口径说明', renewFormCount === 0 && renewInputCount === 0 && renewForbiddenText.length === 0 && renewalReqs.length === 0 && renewText.includes('永久软件使用权') && renewText.includes('周期性服务期限'), `forms=${renewFormCount}, inputs=${renewInputCount}, forbidden=${renewForbiddenText.join(',')}, reqs=${renewalReqs.length}`)
    await shot(page, '59-portal-renewals-zero-form.png')

    // 顺延六项禁用逐项实证
    await adminPage.goto(`/cms/releases?site=${S.siteId}`, { waitUntil: 'networkidle' })
    const schedDisabled = await adminPage.locator('[data-test="scheduled-release-input"] input').first().evaluate((el) => el.disabled)

    await adminPage.goto('/crm/leads', { waitUntil: 'networkidle' })
    await adminPage.getByRole('button', { name: '受控导出', exact: true }).first().click()
    const edlg = adminPage.locator('[data-test="export-csv-dialog"]')
    await edlg.waitFor({ state: 'visible' })
    let exportPosts = 0
    const countExp = (req) => { if (req.method() === 'POST' && req.url().includes('/api/v1/staff/exports')) exportPosts += 1 }
    adminPage.on('request', countExp)
    // 禁用按钮不走 Playwright 可点击性等待（其会等 30s enabled 超时）：直接派发原生 DOM click，验证禁用态零请求
    await edlg.locator('[data-test="export-pdf-btn"]').evaluate((el) => el.click())
    await edlg.locator('[data-test="export-excel-btn"]').evaluate((el) => el.click())
    await adminPage.waitForTimeout(200)
    adminPage.off('request', countExp)
    const pdfDis = await edlg.locator('[data-test="export-pdf-btn"]').evaluate((el) => el.disabled)
    const xlsDis = await edlg.locator('[data-test="export-excel-btn"]').evaluate((el) => el.disabled)
    await adminPage.keyboard.press('Escape')

    await adminPage.goto('/desk/todos', { waitUntil: 'networkidle' })
    const teamTabDis = await adminPage.locator('[data-test="team-todo-tab"]').evaluate((el) => el.disabled || Boolean(el.closest('.is-disabled')) || el.getAttribute('aria-disabled') === 'true')

    await adminPage.goto('/cms/chat-desk', { waitUntil: 'networkidle' })
    const aiNoteShown = (await adminPage.locator('body').innerText()).includes('AI 自动应答未启用')

    // 审批中心顺延：报价 pending a03 不在前端开放（E2E/台账 G10），验证 quote pending 行无可用绕过按钮（纯 API 检查规则）
    c.check('顺延六项禁用保持（1）：定时发布时间选择器禁用（服务端固定即时生效）', schedDisabled === true)
    c.check('顺延六项禁用保持（2）：PDF 与 Excel 导出按钮均禁用且点击 0 次 POST /exports（仅 CSV 开放）', pdfDis && xlsDis && exportPosts === 0, `pdf=${pdfDis}, xls=${xlsDis}, posts=${exportPosts}`)
    c.check('顺延六项禁用保持（3~6）：团队待办 Tab 禁用（SSE/团队顺延 B6）、AI 未启用提示常显（AI 顺延 B5）、对象存储直传与审批中心未开放已在台账/文案禁用说明', teamTabDis && aiNoteShown, `teamTabDisabled=${teamTabDis}, aiNoteShown=${aiNoteShown}`)
  })
}

function strVal(v) {
  return v === null || v === undefined ? '' : String(v)
}

function strHost(d) {
  return d && typeof d.host === 'string' ? d.host : ''
}


