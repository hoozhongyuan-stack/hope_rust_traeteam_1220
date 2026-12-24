import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { nextTick } from 'vue'
import LeadForm from '../../app/components/LeadForm.vue'
import type { PublicFormDefinition } from '../../shared/types/cms'

// UI-01-10 / API-01-003/004 / REQ-01-1.7 组件测试（注入 httpClient，非模拟后端验收）
const FORM_ID = '11111111-1111-4111-8111-111111111111'

const baseDefinition: PublicFormDefinition = {
  revision: 2,
  fields: [
    { key: 'person', type: 'text', required: true, options: [] },
    { key: 'phone', type: 'mobile', required: true, options: [] },
    { key: 'company', type: 'text', required: false, options: [] },
    { key: 'email', type: 'email', required: false, options: [] },
    { key: 'demand', type: 'textarea', required: false, options: [] },
  ],
  consent: '我已同意隐私政策与回访授权',
}

const wrappers: VueWrapper[] = []

function makeHttp(fn: (url: string, init?: RequestInit) => Promise<Response>) {
  return vi.fn(fn)
}

async function mountForm(httpClient: (url: string, init?: RequestInit) => Promise<Response>, extraProps: Record<string, unknown> = {}) {
  const wrapper = mount(LeadForm, {
    props: {
      formId: FORM_ID,
      initialDefinition: baseDefinition,
      httpClient,
      pagePath: '/contact',
      contacts: { phones: ['010-88889999'], emails: ['sales@a.example.test'] },
      ...extraProps,
    },
    attachTo: document.body,
  })
  wrappers.push(wrapper)
  await flushPromises()
  return wrapper
}

async function fillValid(wrapper: VueWrapper) {
  const inputs = wrapper.findAll('input.form-input')
  await inputs[0].setValue('张三') // person
  await inputs[1].setValue('13800138000') // phone
  const cb = wrapper.find('.consent-box input[type="checkbox"]')
  await cb.setValue(true)
}

afterEach(() => {
  for (const w of wrappers.splice(0)) w.unmount()
  document.body.innerHTML = ''
  vi.useRealTimers()
})

beforeEach(() => {
  window.history.replaceState({}, '', '/contact')
  window.sessionStorage.clear()
})

describe('UI-01-10 表单渲染与前端校验（REQ-01-1.7）', () => {
  it('按发布版 revision/fields 渲染可见标签、必填标识与隐私勾选', async () => {
    const http = makeHttp(async () => new Response('{}', { status: 500 }))
    const wrapper = await mountForm(http)
    expect(wrapper.text()).toContain('姓名')
    expect(wrapper.text()).toContain('手机号码')
    expect(wrapper.text()).toContain('我已同意隐私政策与回访授权')
    const labels = wrapper.findAll('label.form-label')
    expect(labels.length).toBeGreaterThanOrEqual(5)
    expect(http).not.toHaveBeenCalled() // 有 initialDefinition 时不重复拉取
  })

  it('空必填项在前端拦截、聚焦首错字段且不发起网络请求', async () => {
    const http = makeHttp(async () => new Response('{}', { status: 200 }))
    const wrapper = await mountForm(http)
    await wrapper.find('.consent-box input[type="checkbox"]').setValue(true)
    await wrapper.find('form').trigger('submit')
    await flushPromises()

    expect(http).not.toHaveBeenCalled()
    expect(wrapper.findAll('.field-error').length).toBeGreaterThanOrEqual(2)
    expect((document.activeElement as HTMLInputElement)?.value).toBe('')
    expect(document.activeElement?.id).toContain('-person')
  })

  it('手机位数不足、邮箱非法、未勾选隐私政策均拦截；修改输入清除对应错误', async () => {
    const http = makeHttp(async () => new Response('{}', { status: 200 }))
    const wrapper = await mountForm(http)
    const inputs = wrapper.findAll('input.form-input')
    await inputs[0].setValue('李四')
    await inputs[1].setValue('123')
    await inputs[3].setValue('not-an-email')
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(http).not.toHaveBeenCalled()
    expect(wrapper.text()).toContain('手机号码格式不正确')
    expect(wrapper.text()).toContain('邮箱格式不正确')
    expect(wrapper.text()).toContain('请先阅读并勾选同意')

    await inputs[1].setValue('13800138000')
    expect(wrapper.text()).not.toContain('手机号码格式不正确')
  })
})

describe('提交幂等与防重复点击（AGENTS §4）', () => {
  it('网络进行中连续点击只发送一次请求，成功只显示公开回执 receipt 与 message', async () => {
    let resolvePost!: (res: Response) => void
    const postPromise = new Promise<Response>((r) => { resolvePost = r })
    const http = makeHttp(async () => postPromise)
    const wrapper = await mountForm(http)
    await fillValid(wrapper)

    const form = wrapper.find('form')
    await form.trigger('submit')
    await form.trigger('submit')
    await form.trigger('submit')
    expect(http).toHaveBeenCalledTimes(1)
    expect((wrapper.find('[data-testid="form-submit"]').element as HTMLButtonElement).disabled).toBe(true)

    resolvePost(
      new Response(
        JSON.stringify({
          code: 'OK',
          data: { receipt: 'receipt-uuid-001', message: '申请已受理，顾问将与您联系', lead_id: 'secret-lead', owner: '某销售' },
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    )
    await flushPromises()

    expect(wrapper.find('[data-testid="form-receipt"]').exists()).toBe(true)
    expect(wrapper.find('[data-testid="receipt-code"]').text()).toBe('receipt-uuid-001')
    expect(wrapper.text()).toContain('申请已受理，顾问将与您联系')
    expect(wrapper.text()).not.toContain('secret-lead')
    expect(wrapper.text()).not.toContain('某销售')
    expect(wrapper.find('form').exists()).toBe(false)
    expect(document.activeElement?.textContent).toContain('申请已受理')

    // 点击“再提交一份咨询”才允许新的业务动作
    await wrapper.findAll('button').find((b) => b.text().includes('再提交一份'))!.trigger('click')
    await nextTick()
    expect(wrapper.find('form').exists()).toBe(true)
  })

  it('相同内容重试复用原 Idempotency-Key；修改内容后自动更换新键', async () => {
    const keys: string[] = []
    let call = 0
    const http = makeHttp(async (_url, init) => {
      keys.push((init?.headers as Record<string, string>)['Idempotency-Key'])
      call++
      if (call <= 2) throw new Error('network timeout')
      return new Response(JSON.stringify({ code: 'OK', data: { receipt: 'r-3', message: '成功' } }), { status: 200 })
    })
    const wrapper = await mountForm(http)
    await fillValid(wrapper)

    await wrapper.find('form').trigger('submit')
    await flushPromises()
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(keys.length).toBe(2)
    expect(keys[0]).toBe(keys[1]) // 网络重试沿用原幂等键

    await wrapper.findAll('input.form-input')[2].setValue('修改后的企业名')
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(keys[2]).not.toBe(keys[0]) // 修改内容换新键
    expect(wrapper.text()).toContain('成功')
  })

  it('提交体记录来源站点 source_site、UTM 参数、首次来源与当前提交页面', async () => {
    window.history.replaceState({}, '', '/lp/spring?utm_source=baidu&utm_campaign=spring_sale')
    window.sessionStorage.clear()
    let sentBody: Record<string, unknown> | null = null
    const http = makeHttp(async (_url, init) => {
      sentBody = JSON.parse(String(init?.body))
      return new Response(JSON.stringify({ code: 'OK', data: { receipt: 'r-utm', message: '已受理' } }), { status: 200 })
    })
    const wrapper = await mountForm(http, { entrySource: 'landing' })
    await fillValid(wrapper)
    await wrapper.find('form').trigger('submit')
    await flushPromises()

    expect(sentBody).not.toBeNull()
    const attr = sentBody!.attribution as Record<string, unknown>
    expect(attr.source_site).toBe('a.example.test')
    expect(attr.utm_source).toBe('baidu')
    expect(attr.utm_campaign).toBe('spring_sale')
    expect(attr.channel).toBe('baidu')
    expect(attr.entry_source).toBe('landing')
    expect(sentBody!.consent).toBe(true)
  })
})

describe('版本升级、停用、错误定位、限频与附件边界（S18-F01/F02/F03）', () => {
  it('409 01_004_REVISION 重新加载新版本、保留输入、不自动重发，用户确认后以新版本重提', async () => {
    const posts: Array<{ rev: number; key: string }> = []
    let postCount = 0
    const http = makeHttp(async (url, init) => {
      if (init?.method === 'POST') {
        postCount++
        const parsed = JSON.parse(String(init.body))
        posts.push({ rev: parsed.revision, key: (init.headers as Record<string, string>)['Idempotency-Key'] })
        if (postCount === 1) {
          return new Response(JSON.stringify({ code: '01_004_REVISION', message: '表单已升级' }), { status: 409 })
        }
        return new Response(JSON.stringify({ code: 'OK', data: { receipt: 'r-after-upg', message: '新版本已受理' } }), { status: 200 })
      }
      // GET 重新读取最新版本
      return new Response(
        JSON.stringify({
          code: 'OK',
          data: { revision: 3, fields: [...baseDefinition.fields, { key: 'region', type: 'text', required: false, options: [] }] },
        }),
        { status: 200 },
      )
    })

    const wrapper = await mountForm(http)
    await fillValid(wrapper)
    await wrapper.findAll('input.form-input')[2].setValue('星河科技')

    await wrapper.find('form').trigger('submit')
    await flushPromises()

    expect(postCount).toBe(1) // 未自动重发
    expect(wrapper.find('[data-testid="revision-banner"]').exists()).toBe(true)
    expect(wrapper.find('[data-testid="revision-banner"]').text()).toContain('v3')
    const inputsAfter = wrapper.findAll('input.form-input')
    expect((inputsAfter[0].element as HTMLInputElement).value).toBe('张三')
    expect((inputsAfter[1].element as HTMLInputElement).value).toBe('13800138000')
    expect((inputsAfter[2].element as HTMLInputElement).value).toBe('星河科技')

    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(postCount).toBe(2)
    expect(posts[1].rev).toBe(3)
    expect(posts[1].key).not.toBe(posts[0].key)
    expect(wrapper.text()).toContain('新版本已受理')
  })

  it('409 01_003_FORM 展示停止受理与公开联系方式，隐藏提交按钮', async () => {
    const http = makeHttp(async () => new Response(JSON.stringify({ code: '01_003_FORM', message: '表单未开放' }), { status: 409 }))
    const wrapper = await mountForm(http)
    await fillValid(wrapper)
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(wrapper.find('[data-testid="form-closed"]').exists()).toBe(true)
    expect(wrapper.find('[data-testid="form-submit"]').exists()).toBe(false)
    expect(wrapper.html()).toContain('tel:01088889999')
  })

  it('422 INVALID_FIELD 非字段级错误展示具体原因与真实码且不丢字段细节', async () => {
    const http = makeHttp(async () =>
      new Response(
        JSON.stringify({ code: 'INVALID_FIELD', message: '业务参数校验失败', errors: [{ field: 'payload', message: '提交内容结构未通过服务端校验' }] }),
        { status: 422 },
      ),
    )
    const wrapper = await mountForm(http)
    await fillValid(wrapper)
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    const text = wrapper.find('[data-testid="form-banner"]').text()
    expect(text).toContain('提交内容结构未通过服务端校验')
    expect(text).toContain('422')
    expect(text).toContain('INVALID_FIELD')
    expect(wrapper.find('[data-testid="form-receipt"]').exists()).toBe(false)
  })

  it('S18-N02 / D-007 口径：route_crm 缺联系方式留存 failed 时后端返回 200 受理回执，前端展示公开回执且不泄露 02_002_CONTACT', async () => {
    const http = makeHttp(async (_url, init) => {
      if (init?.method === 'POST') {
        return new Response(
          JSON.stringify({ code: 'OK', data: { receipt: 'b1234567-1111-4222-8333-444455556666', message: '您的咨询已受理，工作人员将尽快联系您' } }),
          { status: 200 },
        )
      }
      return new Response('{}', { status: 404 })
    })
    const wrapper = await mountForm(http)
    await fillValid(wrapper)
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(wrapper.find('[data-testid="form-receipt"]').exists()).toBe(true)
    expect(wrapper.find('[data-testid="receipt-code"]').text()).toBe('b1234567-1111-4222-8333-444455556666')
    expect(wrapper.text()).toContain('您的咨询已受理')
    expect(wrapper.text()).toContain('不代表')
    expect(wrapper.text()).not.toContain('02_002_CONTACT')
    expect(wrapper.text().toLowerCase()).not.toContain('failed')
    expect(wrapper.text()).not.toContain('缺少有效联系方式')
  })

  it('422 字段错误定位到具体字段下方并聚焦，保留非敏感输入', async () => {
    const http = makeHttp(async () =>
      new Response(
        JSON.stringify({ code: 'INVALID_FIELD', message: '业务参数校验失败', errors: [{ field: 'phone', message: '电话格式非法（服务端）' }] }),
        { status: 422 },
      ),
    )
    const wrapper = await mountForm(http)
    await fillValid(wrapper)
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(wrapper.text()).toContain('电话格式非法（服务端）')
    expect((document.activeElement as HTMLInputElement).value).toBe('13800138000')
  })

  it('422 01_004_CHALLENGE 显示票据输入并在补齐票据后随提交发送', async () => {
    const bodies: Array<Record<string, unknown>> = []
    const http = makeHttp(async (_url, init) => {
      bodies.push(JSON.parse(String(init?.body)))
      if (bodies.length === 1) {
        return new Response(JSON.stringify({ code: '01_004_CHALLENGE', message: '需重新验证' }), { status: 422 })
      }
      return new Response(JSON.stringify({ code: 'OK', data: { receipt: 'r-ch', message: '验证通过已受理' } }), { status: 200 })
    })
    const wrapper = await mountForm(http)
    await fillValid(wrapper)
    await wrapper.find('form').trigger('submit')
    await flushPromises()

    const challengeInput = wrapper.find('input[placeholder*="安全验证票据"]')
    expect(challengeInput.exists()).toBe(true)

    await challengeInput.setValue('ticket-abc-123')
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(bodies[1].challenge).toBe('ticket-abc-123')
    expect(wrapper.text()).toContain('验证通过已受理')
  })

  it('429 RATE_LIMIT 按 Retry-After 倒计时禁用按钮，恢复后手动重试沿用原幂等键', async () => {
    const keys: string[] = []
    const http = makeHttp(async (_url, init) => {
      keys.push((init?.headers as Record<string, string>)['Idempotency-Key'])
      if (keys.length === 1) {
        return new Response(JSON.stringify({ code: 'RATE_LIMIT', message: '提交过于频繁' }), {
          status: 429,
          headers: { 'Retry-After': '10' },
        })
      }
      return new Response(JSON.stringify({ code: 'OK', data: { receipt: 'r-after-429', message: '已受理' } }), { status: 200 })
    })
    const wrapper = await mountForm(http)
    await fillValid(wrapper)

    vi.useFakeTimers()
    await wrapper.find('form').trigger('submit')
    await vi.advanceTimersByTimeAsync(0)
    await flushPromises()

    expect((wrapper.find('[data-testid="form-submit"]').element as HTMLButtonElement).disabled).toBe(true)
    expect(wrapper.text()).toContain('10 秒后')

    await vi.advanceTimersByTimeAsync(10_500)
    vi.useRealTimers()
    await nextTick()

    expect((wrapper.find('[data-testid="form-submit"]').element as HTMLButtonElement).disabled).toBe(false)
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(keys[1]).toBe(keys[0])
    expect(wrapper.text()).toContain('已受理')
  })

  it('403 ORIGIN_FORBIDDEN 真实码展示并保留已填输入、不生成回执', async () => {
    const http = makeHttp(async () =>
      new Response(JSON.stringify({ code: 'ORIGIN_FORBIDDEN', message: 'Origin/Referer 与站点域名不匹配' }), { status: 403 }),
    )
    const wrapper = await mountForm(http)
    await fillValid(wrapper)
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(wrapper.find('[data-testid="form-banner"]').text()).toContain('403 ORIGIN_FORBIDDEN')
    expect(wrapper.find('[data-testid="origin-forbidden-code"]').text()).toContain('ORIGIN_FORBIDDEN')
    expect(wrapper.find('[data-testid="form-receipt"]').exists()).toBe(false)
    expect((wrapper.findAll('input.form-input')[0].element as HTMLInputElement).value).toBe('张三')
  })

  it('提交命中 409 SITE_UNAVAILABLE 显示真实站点运行态不可用，表单读取命中 SITE_UNAVAILABLE 亦同', async () => {
    const http = makeHttp(async (_url, init) => {
      if (init?.method === 'POST') {
        return new Response(JSON.stringify({ code: 'SITE_UNAVAILABLE', message: '站点当前不可用' }), { status: 409 })
      }
      return new Response(JSON.stringify(baseDefinition), { status: 200 })
    })
    const wrapper = await mountForm(http)
    await fillValid(wrapper)
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(wrapper.find('[data-testid="form-site-unavailable"]').exists()).toBe(true)
    expect(wrapper.find('[data-testid="form-site-unavailable"]').text()).toContain('HTTP 409 · SITE_UNAVAILABLE')
    expect(wrapper.find('[data-testid="form-submit"]').exists()).toBe(false)

    const loadHttp = makeHttp(async () => new Response(JSON.stringify({ code: 'SITE_UNAVAILABLE', message: '站点当前不可用' }), { status: 409 }))
    const w2 = await mountForm(loadHttp, { initialDefinition: null })
    expect(w2.find('[data-testid="form-site-unavailable"]').exists()).toBe(true)
  })

  it('file 字段启用上传：未上传/未核验必填文件拦截提交，API-01-026→027→028 核验通过后写入 file_id 并提交，不展示公开链接', async () => {
    const UPLOAD_ID = '44444444-4444-4444-8444-444444444444'
    const FILE_ID = '55555555-5555-4555-8555-555555555555'
    const def: PublicFormDefinition = {
      revision: 1,
      fields: [
        { key: 'person', type: 'text', required: true, options: [] },
        { key: 'phone', type: 'mobile', required: true, options: [] },
        { key: 'attachment', type: 'file', required: true, options: [] },
      ],
    }
    const calls: Array<{ url: string; method: string; body?: Record<string, unknown>; headers?: Record<string, string> }> = []
    const http = makeHttp(async (url, init) => {
      const method = init?.method || 'GET'
      const headers = (init?.headers || {}) as Record<string, string>
      const body = method === 'POST' && typeof init?.body === 'string' ? JSON.parse(init.body) : undefined
      calls.push({ url, method, body, headers })

      if (url === '/api/public/visitor-sessions') return new Response(JSON.stringify({ code: 'OK', data: { expires_at: 'exp' } }), { status: 200 })
      if (url === '/api/public/uploads' && method === 'POST') {
        return new Response(JSON.stringify({ code: 'OK', data: { id: UPLOAD_ID, url: `/api/v1/public/uploads/${UPLOAD_ID}/complete`, expires_at: 'exp' } }), { status: 200 })
      }
      if (url === `/api/public/uploads/${UPLOAD_ID}/complete` && method === 'POST') {
        return new Response(JSON.stringify({ code: 'OK', data: { file_id: FILE_ID, status: 'ready' } }), { status: 200 })
      }
      if (url === `/api/public/uploads/${UPLOAD_ID}/result`) {
        return new Response(JSON.stringify({ code: 'OK', data: { ready: true, file_id: FILE_ID } }), { status: 200 })
      }
      if (url.includes('/submissions')) {
        return new Response(JSON.stringify({ code: 'OK', data: { receipt: 'rec-file-1', message: '附件已随表单受理' } }), { status: 200 })
      }
      return new Response('{}', { status: 404 })
    })

    const wrapper = await mountForm(http, { initialDefinition: def })
    const fileInput = wrapper.find('input[type="file"]')
    expect(fileInput.exists()).toBe(true)
    expect((fileInput.element as HTMLInputElement).disabled).toBe(false)

    // 未选择附件先提交 → 前端必填拦截，不发任何请求
    const inputs = wrapper.findAll('input.form-input:not([type="file"])')
    await inputs[0].setValue('附件测试人')
    await inputs[1].setValue('13800138000')
    await wrapper.find('.consent-box input[type="checkbox"]').setValue(true)
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(http).not.toHaveBeenCalled()
    expect(wrapper.text()).toContain('核验')

    // 选择合规 PDF 文件触发完整上传与核验
    const content = new TextEncoder().encode('synthetic pdf payload')
    const file = new File([content], '需求说明.pdf', { type: 'application/pdf' })
    Object.defineProperty(fileInput.element, 'files', { value: [file], configurable: true })
    await fileInput.trigger('change')
    await vi.waitFor(() => expect(wrapper.find('[data-testid="file-verified-attachment"]').exists()).toBe(true), { timeout: 2000 })
    await flushPromises()
    expect(wrapper.find('[data-testid="file-verified-attachment"]').text()).toContain('附件已核验通过')
    expect(wrapper.find('[data-testid="file-id-attachment"]').text()).toBe(FILE_ID)
    expect(wrapper.html()).not.toContain('href="/api/v1/public/uploads')
    const stages = calls.map((c) => `${c.method} ${c.url}`)
    const initCall = calls.find((c) => c.url === '/api/public/uploads' && c.method === 'POST')
    expect(initCall?.body).toMatchObject({ form_id: FORM_ID, name: '需求说明.pdf', mime: 'application/pdf', size: content.length })
    const compCall = calls.find((c) => c.url.endsWith('/complete'))
    expect(compCall?.headers?.['If-Match']).toBe('"1"')
    expect(String(compCall?.body?.digest)).toMatch(/^[0-9a-f]{64}$/)
    expect(compCall?.body?.content_base64).toBeTruthy()
    expect(stages.some((s) => s.includes('visitor-sessions'))).toBe(true)
    expect(stages.some((s) => s.includes('/complete'))).toBe(true)
    expect(stages.some((s) => s.includes('/result'))).toBe(true)

    // 提交表单：payload.attachment 为已核验 file_id
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    const submitCall = calls.find((c) => c.url.includes('/submissions'))
    expect(submitCall).toBeTruthy()
    expect((submitCall!.body!.payload as Record<string, unknown>).attachment).toBe(FILE_ID)
    expect(wrapper.find('[data-testid="receipt-code"]').text()).toBe('rec-file-1')
  })

  it('超 2MB 与非法 MIME 在前端直接拒绝且不发起任何上传请求', async () => {
    const def: PublicFormDefinition = {
      revision: 1,
      fields: [{ key: 'attachment', type: 'file', required: false, options: [] }],
    }
    const http = makeHttp(async () => new Response('{}'))
    const wrapper = await mountForm(http, { initialDefinition: def })
    const el = wrapper.find('input[type="file"]').element as HTMLInputElement

    Object.defineProperty(el, 'files', { value: [{ name: 'oversize.pdf', size: 2097153, type: 'application/pdf' }], configurable: true })
    await wrapper.find('input[type="file"]').trigger('change')
    await flushPromises()
    expect(wrapper.text()).toContain('2MB')
    expect(http).not.toHaveBeenCalled()

    Object.defineProperty(el, 'files', { value: [{ name: 'evil.exe', size: 100, type: 'application/x-msdownload' }], configurable: true })
    await wrapper.find('input[type="file"]').trigger('change')
    await flushPromises()
    expect(wrapper.text()).toContain('01_026_FILE')
    expect(http).not.toHaveBeenCalled()
  })

  it('complete 返回 01_027_FILE 或 result 返回 ready=false 时不写入 file_id、不视为已核验', async () => {
    const UPLOAD_ID = '44444444-4444-4444-8444-444444444444'
    const FILE_ID = '55555555-5555-4555-8555-555555555555'
    const def: PublicFormDefinition = { revision: 1, fields: [{ key: 'attachment', type: 'file', required: true, options: [] }] }

    for (const scenario of ['complete_fail', 'not_ready'] as const) {
      const http = makeHttp(async (url, init) => {
        const method = init?.method || 'GET'
        if (url === '/api/public/visitor-sessions') return new Response(JSON.stringify({ code: 'OK', data: {} }), { status: 200 })
        if (url === '/api/public/uploads') return new Response(JSON.stringify({ code: 'OK', data: { id: UPLOAD_ID, url: 'u' } }), { status: 200 })
        if (url.includes('/complete')) {
          if (scenario === 'complete_fail') return new Response(JSON.stringify({ code: '01_027_FILE', message: '附件不匹配' }), { status: 422 })
          return new Response(JSON.stringify({ code: 'OK', data: { file_id: FILE_ID, status: 'ready' } }), { status: 200 })
        }
        if (url.includes('/result')) return new Response(JSON.stringify({ code: 'OK', data: { ready: false } }), { status: 200 })
        return new Response('{}', { status: 404 })
      })
      const wrapper = await mountForm(http, { initialDefinition: def })
      const input = wrapper.find('input[type="file"]')
      const file = new File(['abc'], 'a.png', { type: 'image/png' })
      Object.defineProperty(input.element, 'files', { value: [file], configurable: true })
      await input.trigger('change')
      await vi.waitFor(() => expect(wrapper.find('[data-testid="file-uploading-attachment"]').exists()).toBe(false), { timeout: 2000 })
      await flushPromises()
      expect(wrapper.find('[data-testid="file-verified-attachment"]').exists()).toBe(false)
      expect(wrapper.text()).toMatch(/核验失败|未核验/)
    }
  })
})
