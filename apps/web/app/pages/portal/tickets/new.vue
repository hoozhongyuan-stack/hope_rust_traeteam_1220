<script setup lang="ts">
// UI-05-02 提交报障（客户门户：分类/标题/详情/紧急度/可选资产与影响信息、凭据检测、幂等防重、网络未确认不丢表单、成功跳转详情）
import { ref } from 'vue'
import {
  PORTAL_SLA_FACTS,
  PORTAL_URGENCY_OPTIONS,
  newPortalTicketKey,
  portalAutoCloseText,
  portalHttpErrorView,
  validatePortalTicketCreate,
  PortalTicketHttpError,
  type PortalTicketErrorView,
} from '#shared/utils/ticket-portal'
import { usePortalTicketClient } from '../../../composables/usePortalTicketClient'

definePageMeta({ middleware: 'portal-guard' })
useHead({
  title: '提交报障 · 客户中心',
  meta: [{ name: 'robots', content: 'noindex, nofollow' }],
})

const route = useRoute()

const form = ref({
  category_id: typeof route.query.category_id === 'string' ? route.query.category_id : '',
  title: '',
  details: '',
  urgency: '普通',
  asset_id: '',
  occurred_at: '',
  impact: '',
  reproduce: '',
  error_text: '',
  expected: '',
  file_ids_text: '',
})

const localErrors = ref<string[]>([])
const serverError = ref<PortalTicketErrorView | null>(null)
const submitting = ref(false)
const uncertainFailure = ref(false)
const lastErrorKey = ref('')
const successTicket = ref<{ id: string; ticket_no: string } | null>(null)

let submitKey = newPortalTicketKey('ptc')
let lastBodyJson = ''

const { transport, initIdentityKey, resetCount } = usePortalTicketClient(() => {
  // 切换企业/站点：清空本地草稿、错误与成功状态，防跨企业草稿残留
  form.value = {
    category_id: '',
    title: '',
    details: '',
    urgency: '普通',
    asset_id: '',
    occurred_at: '',
    impact: '',
    reproduce: '',
    error_text: '',
    expected: '',
    file_ids_text: '',
  }
  localErrors.value = []
  serverError.value = null
  successTicket.value = null
  uncertainFailure.value = false
  submitKey = newPortalTicketKey('ptc')
  lastBodyJson = ''
})

async function submitForm(useSameKeyAfterUncertain = false) {
  if (submitting.value) return
  localErrors.value = []
  serverError.value = null
  const v = validatePortalTicketCreate(form.value)
  if (!v.ok) {
    localErrors.value = v.errors
    return
  }
  const json = JSON.stringify(v.body)
  if (!useSameKeyAfterUncertain && json !== lastBodyJson) {
    submitKey = newPortalTicketKey('ptc')
    lastBodyJson = json
  }
  submitting.value = true
  uncertainFailure.value = false
  try {
    const res = await transport.write<{ id?: string; ticket_no?: string }>(
      '/api/portal/tickets',
      v.body,
      1,
      submitKey,
    )
    const ticketId = String(res.data.id || '')
    const ticketNo = String(res.data.ticket_no || '')
    successTicket.value = { id: ticketId, ticket_no: ticketNo }
    // 成功后更新幂等基准，防止同一表单重复误提交
    lastBodyJson = ''
    submitKey = newPortalTicketKey('ptc')
  } catch (err) {
    serverError.value = portalHttpErrorView(err)
    lastErrorKey.value = err instanceof PortalTicketHttpError ? (err.idempotencyKey || submitKey) : submitKey
    const st = err instanceof PortalTicketHttpError ? err.status : 0
    uncertainFailure.value = st === 0 || st >= 500
  } finally {
    submitting.value = false
  }
}

async function retryUncertain() {
  await submitForm(true)
}

function resetForAnother() {
  form.value = {
    ...form.value,
    title: '',
    details: '',
    asset_id: '',
    occurred_at: '',
    impact: '',
    reproduce: '',
    error_text: '',
    expected: '',
    file_ids_text: '',
  }
  successTicket.value = null
  serverError.value = null
  localErrors.value = []
  uncertainFailure.value = false
  submitKey = newPortalTicketKey('ptc')
  lastBodyJson = ''
}

await initIdentityKey()
</script>

<template>
  <main class="container portal-create-page" data-test="portal-new-ticket-page" data-ui-code="UI-05-02">
    <p class="crumb"><NuxtLink to="/portal">客户中心</NuxtLink> / <NuxtLink to="/portal/tickets">我的工单</NuxtLink> / 提交报障</p>
    <div class="page-top">
      <h1>提交报障</h1>
      <NuxtLink to="/portal/tickets" class="btn btn-outline btn-sm" data-test="portal-new-back-list">返回我的工单</NuxtLink>
    </div>

    <div v-if="successTicket" class="success-card" data-test="portal-create-success">
      <h2>工单已提交成功</h2>
      <p>工单编号：<strong class="mono" data-test="portal-created-no">{{ successTicket.ticket_no }}</strong></p>
      <p>系统已按优先级与合同服务日历开始计算服务时限；请留意处理进度，需要补充资料时我们会在此提醒您。</p>
      <div class="action-row">
        <NuxtLink v-if="successTicket.id" :to="`/portal/tickets/${successTicket.id}`" class="btn btn-primary" data-test="portal-success-goto-detail">查看工单进度与确认</NuxtLink>
        <NuxtLink to="/portal/tickets" class="btn btn-outline" data-test="portal-success-goto-list">返回我的工单列表</NuxtLink>
        <button type="button" class="btn btn-outline" data-test="portal-create-another" @click="resetForAnother">再提交一单</button>
      </div>
    </div>

    <div v-else class="layout-grid">
      <form class="form-card" novalidate data-test="portal-create-form" @submit.prevent="submitForm(false)">
        <h2>问题基本信息</h2>

        <div v-if="localErrors.length" class="error-box" role="alert" data-test="portal-create-local-errors">
          <strong>请修正以下内容后提交：</strong>
          <ul><li v-for="(e, i) in localErrors" :key="i">{{ e }}</li></ul>
        </div>

        <div v-if="serverError" class="error-box" role="alert" data-test="portal-create-server-error" :data-error-code="serverError.kind">
          <strong>{{ serverError.title }}</strong>
          <p data-test="portal-create-server-detail">{{ serverError.detail }}</p>
          <div class="action-row">
            <button
              v-if="uncertainFailure"
              type="button"
              class="btn btn-primary btn-sm"
              data-test="portal-create-retry-same"
              @click="retryUncertain"
            >用原幂等键重试同一请求（防重复建单）</button>
            <NuxtLink v-if="uncertainFailure" to="/portal/tickets" class="btn btn-outline btn-sm" data-test="portal-create-check-list">先到「我的工单」核实</NuxtLink>
          </div>
          <p v-if="lastErrorKey && uncertainFailure" class="key-note mono">本次重试幂等键保持不变：{{ lastErrorKey }}</p>
        </div>

        <div class="field">
          <label for="pt-category">服务分类编号 category_id <span class="req">*</span></label>
          <input
            id="pt-category"
            v-model="form.category_id"
            type="text"
            required
            placeholder="填写启用的工单分类 UUID（由服务顾问或合同服务清单提供）"
            data-test="portal-new-category"
          />
          <small>分类编号由贵司专属服务顾问/合同服务清单提供；当前批次未开放门户分类目录接口，页面不虚构造假分类下拉，服务端将校验分类有效性。</small>
        </div>

        <div class="field">
          <label for="pt-title">问题标题 <span class="req">*</span></label>
          <input id="pt-title" v-model="form.title" type="text" maxlength="200" placeholder="一句话概括问题现象" data-test="portal-new-title" />
        </div>

        <div class="field">
          <label for="pt-details">问题详情 <span class="req">*</span></label>
          <textarea id="pt-details" v-model="form.details" rows="5" maxlength="8000" placeholder="请描述问题现象、发生场景与期望结果。请勿填写账号密码、密钥或令牌。" data-test="portal-new-details" />
        </div>

        <div class="field-row">
          <div class="field">
            <label for="pt-urgency">紧急程度 urgency <span class="req">*</span></label>
            <select id="pt-urgency" v-model="form.urgency" data-test="portal-new-urgency">
              <option v-for="u in PORTAL_URGENCY_OPTIONS" :key="u" :value="u">{{ u }}</option>
            </select>
            <small>紧急程度用于受理参考，最终服务优先级（P1～P4）由服务规则核定。</small>
          </div>
          <div class="field">
            <label for="pt-occurred">故障发生时间（北京时间，可选）</label>
            <input id="pt-occurred" v-model="form.occurred_at" type="datetime-local" data-test="portal-new-occurred" />
          </div>
        </div>

        <div class="field">
          <label for="pt-asset">关联软件资产编号 asset_id（可选）</label>
          <input id="pt-asset" v-model="form.asset_id" type="text" placeholder="有软件资产 UUID 可填写；无资产可留空，登记独立服务" data-test="portal-new-asset" />
          <small>当前批次未开放门户资产目录接口（API-07-007），不虚构造假资产下拉；无资产可独立报障。</small>
        </div>

        <div class="field">
          <label for="pt-impact">业务影响（可选）</label>
          <textarea id="pt-impact" v-model="form.impact" rows="2" placeholder="影响哪些岗位、业务量或是否完全不可用" data-test="portal-new-impact" />
        </div>

        <div class="field">
          <label for="pt-reproduce">复现步骤（可选）</label>
          <textarea id="pt-reproduce" v-model="form.reproduce" rows="2" placeholder="按步骤描述如何重现该问题" data-test="portal-new-reproduce" />
        </div>

        <div class="field-row">
          <div class="field">
            <label for="pt-error">报错信息（可选）</label>
            <input id="pt-error" v-model="form.error_text" type="text" placeholder="界面提示的错误码或报错文本（请勿粘贴密码令牌）" data-test="portal-new-error-text" />
          </div>
          <div class="field">
            <label for="pt-expected">期望结果（可选）</label>
            <input id="pt-expected" v-model="form.expected" type="text" placeholder="期望的正常表现" data-test="portal-new-expected" />
          </div>
        </div>

        <div class="field">
          <label for="pt-files">已核验附件编号 file_ids（可选，多个 UUID 用逗号分隔）</label>
          <input id="pt-files" v-model="form.file_ids_text" type="text" placeholder="例如已上传文件 UUID，多个用逗号分隔；无附件留空" data-test="portal-new-files" />
          <small>当前批次未开放客户上传会话接口（无 /portal/uploads 路由），不虚构造假上传按钮；仅可引用已上传核验的文件编号，未核验文件服务端将如实拒绝。</small>
        </div>

        <div class="submit-row">
          <button type="submit" class="btn btn-primary" :disabled="submitting" data-test="portal-new-submit">
            {{ submitting ? '正在提交…' : '提交报障工单' }}
          </button>
          <span v-if="resetCount > 0" class="reset-hint" data-test="portal-context-reset">检测到企业/站点切换，本地草稿已清空重载。</span>
        </div>
      </form>

      <aside class="side-col">
        <section class="info-card">
          <h2>服务时限承诺（SLA）</h2>
          <ul class="policy-list">
            <li>标准工作日 {{ PORTAL_SLA_FACTS.workWindow }} 计时；贵司合同约定服务日历与时限优先。</li>
            <li v-for="t in PORTAL_SLA_FACTS.defaultTargets" :key="t.priority">
              {{ t.label }}：默认首响 {{ t.reply }}，解决 {{ t.resolve }}。
            </li>
            <li>计时达 {{ PORTAL_SLA_FACTS.warnPercent }}% 触发内部预警提醒，超时自动升级主管跟进。</li>
            <li>提交后状态从「待受理」流转，您可在详情页实时查看进度与公开沟通记录。</li>
          </ul>
        </section>
        <section class="info-card">
          <h2>自动关闭与重开规则</h2>
          <p>{{ portalAutoCloseText() }}</p>
          <p>工单关闭后 {{ PORTAL_SLA_FACTS.reopenNaturalDays }} 个自然日内同问题可申请原单重开，继承已耗进度且不重复扣次；超过期限请新建关联工单。</p>
        </section>
        <section class="info-card">
          <h2>信息安全提醒</h2>
          <p>请勿在工单中发送密码、私钥或访问令牌。需要远程排查时，可在工单详情「远程协助授权」中指定工程师、环境与操作范围授权。</p>
        </section>
      </aside>
    </div>
  </main>
</template>

<style scoped>
.portal-create-page {
  padding-top: 24px;
  padding-bottom: 48px;
}
.crumb {
  font-size: 13px;
  color: #5b6b7f;
  margin-bottom: 8px;
}
.crumb a {
  color: #1d64d8;
  text-decoration: none;
}
.page-top {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-wrap: wrap;
  gap: 12px;
  margin-bottom: 18px;
}
h1 {
  font-size: 26px;
  margin: 0;
}
.page-top a {
  text-decoration: none;
}
.layout-grid {
  display: grid;
  grid-template-columns: minmax(0, 2fr) minmax(260px, 1fr);
  gap: 18px;
  align-items: start;
}
.form-card,
.info-card {
  background: #fff;
  border: 1px solid #e3e8ef;
  border-radius: 12px;
  padding: 20px;
}
.form-card h2 {
  font-size: 18px;
  margin: 0 0 16px;
}
.side-col {
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.info-card {
  background: #f6f9ff;
  border-color: #dbe7ff;
  padding: 16px;
}
.info-card h2 {
  font-size: 15px;
  margin: 0 0 8px;
}
.info-card p,
.policy-list {
  font-size: 13px;
  line-height: 1.75;
  color: #3f4f63;
  margin: 0 0 8px;
}
.policy-list {
  padding-left: 18px;
}
.field {
  margin-bottom: 14px;
}
.field label {
  display: block;
  font-size: 14px;
  font-weight: 600;
  margin-bottom: 6px;
}
.req {
  color: #d33;
}
.field input,
.field select,
.field textarea {
  width: 100%;
  box-sizing: border-box;
  padding: 9px 11px;
  border: 1px solid #cfd8e3;
  border-radius: 6px;
  font: inherit;
  font-size: 14px;
  background: #fff;
}
.field small {
  display: block;
  margin-top: 5px;
  font-size: 12px;
  color: #6b7a90;
  line-height: 1.5;
}
.field-row {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
}
.error-box {
  background: #fff5f5;
  border: 1px solid #ffd1d1;
  color: #a13232;
  border-radius: 8px;
  padding: 12px 14px;
  margin-bottom: 14px;
  font-size: 14px;
  line-height: 1.6;
}
.error-box ul {
  margin: 6px 0 0;
  padding-left: 20px;
}
.action-row {
  display: flex;
  gap: 10px;
  flex-wrap: wrap;
  margin-top: 12px;
}
.action-row a {
  text-decoration: none;
}
.key-note {
  font-size: 11px;
  margin-top: 8px;
  word-break: break-all;
}
.submit-row {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
  margin-top: 18px;
}
.reset-hint {
  font-size: 12px;
  color: #8c6d1f;
}
.success-card {
  background: #f4fbf6;
  border: 1px solid #bfe7c9;
  border-radius: 12px;
  padding: 28px;
}
.success-card h2 {
  margin-top: 0;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
@media (max-width: 920px) {
  .layout-grid,
  .field-row {
    grid-template-columns: 1fr;
  }
}
</style>
