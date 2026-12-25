<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessage } from 'element-plus'
import PageHeader from '@/components/PageHeader.vue'
import B3ActionDialog, { type B3ActionPayload } from '@/components/b3/B3ActionDialog.vue'
import VersionConflictCard from '@/components/b2/VersionConflictCard.vue'
import { useSessionStore } from '@/stores/session'
import { useB3Context } from '@/composables/b3Context'
import { ctApi } from '@/lib/apiB3'
import { asRows, str, type Row } from '@/lib/b2Types'
import {
  DEFERRED_FEATURES,
  FUEL_NOT_OPEN,
  TBD_40_CONFIRM_NOTE,
  b3Tone,
  buildActionBody,
  buildCheckBody,
  buildEvidenceBody,
  buildSignBody,
  contractActions,
  contractStatusBand,
  describeB3Error,
  firstPaymentGate,
  isFirstPaymentKey,
  legalLabel,
  moneyOrMasked,
  signatureDecisionActions,
  signLabel,
  signReviewBlockReason,
  signStatusLabel,
  textOrMasked,
  versionLabel,
  type B3ActionOption,
  type SignDecisionOption,
} from '@/lib/b3Logic'

const session = useSessionStore()
const ctx = useB3Context()
const route = useRoute()

const denied = ref(false)
const versions = ref<Row[]>([])
const versionId = ref('')
const versionFilter = ref('')
const signFilter = reactive({ evidenceId: '', status: '' })
const eventActor = ref('')
const basisClaim = ref('')

const version = ref<Row | null>(null)
const contract = ref<Row | null>(null)
const signs = ref<Row[]>([])
const events = ref<Row[]>([])
const basisList = ref<Row[]>([])
const loadError = ref('')
const loading = ref(false)

const registerVisible = ref(false)
const registerForm = reactive({ side: '甲方', signer: '', channel: 'offline', evidenceId: '', signedAtLocal: '' })
const registerError = ref('')
const saving = ref(false)

const checkDialog = reactive({ visible: false, sign: null as Row | null, option: null as SignDecisionOption | null })
const evidenceDialog = reactive({ visible: false, conditionKey: '', proofId: '', receiptId: '', error: '' })
const contractDialog = reactive({ visible: false, option: null as B3ActionOption | null })

const me = computed(() => session.me)
const isContractOwner = computed(() => Boolean(contract.value && me.value?.employee_id && str(contract.value, 'owner_id') === me.value.employee_id))
const band = computed(() => (contract.value ? contractStatusBand(contract.value) : []))
const conditions = computed<string[]>(() => {
  const rule = version.value?.effective_rule
  if (rule && typeof rule === 'object' && !Array.isArray(rule)) {
    const ev = (rule as Row).events
    if (Array.isArray(ev) && ev.length) return ev.map(String)
    return ['signed']
  }
  return []
})
const registrantAccountBySign = computed<Record<string, string>>(() => {
  const map: Record<string, string> = {}
  for (const e of events.value) {
    if (str(e, 'kind') !== 'sign') continue
    const f = e.facts && typeof e.facts === 'object' && !Array.isArray(e.facts) ? (e.facts as Row) : {}
    const sid = str(f, 'signature_id')
    const actor = str(e, 'actor_id')
    if (sid && actor) map[sid] = actor
  }
  return map
})
const signReviewReason = computed(() =>
  signReviewBlockReason(signs.value, {
    ownerEmployeeId: contract.value ? str(contract.value, 'owner_id') : '',
    meEmployeeId: me.value?.employee_id || '',
    meAccountId: me.value?.account_id || '',
    registrantAccountBySign: registrantAccountBySign.value,
  }),
)
const firstPaymentGateInfo = computed(() => firstPaymentGate(version.value, contract.value, basisList.value))
const evidenceNeedsReceipt = computed(() => isFirstPaymentKey(evidenceDialog.conditionKey))
const contractOpts = computed<B3ActionOption[]>(() =>
  contract.value
    ? contractActions(contract.value, {
        hasLockedVersion: versions.value.some((v) => str(v, 'state') === 'locked') || str(version.value, 'state') === 'locked',
        signCompleteBlockReason: signReviewReason.value,
        effectBlockReason: firstPaymentGateInfo.value.blocked ? firstPaymentGateInfo.value.reason : '',
      })
    : [],
)

async function loadVersionsForContract(contractId: string) {
  const res = await ctApi.listVersions({ contract_id: contractId, limit: 50 })
  versions.value = res.items
  if (!versions.value.length) {
    versionId.value = ''
    return
  }
  const preferred =
    versions.value.find((v) => str(v, 'state') === 'locked') ||
    versions.value.find((v) => str(v, 'state') === 'active') ||
    [...versions.value].sort((a, b) => Number(b.revision || 0) - Number(a.revision || 0))[0]
  versionId.value = str(preferred, 'id')
  await loadVersion()
}

async function loadSides() {
  if (!versionId.value.trim()) return
  loading.value = true
  loadError.value = ''
  try {
    const vid = versionId.value.trim()
    const v = await ctApi.getVersion(vid)
    version.value = v
    const c = await ctApi.getContract(str(v, 'contract_id')).catch(() => ({}) as Row)
    contract.value = Object.keys(c).length ? c : null
    const q: Record<string, string | number> = { version_id: vid, limit: 50 }
    if (signFilter.evidenceId.trim()) q.evidence_id = signFilter.evidenceId.trim()
    if (signFilter.status) q.status = signFilter.status
    const [sRes, eRes, bRes] = await Promise.all([
      ctApi.listSigns(q),
      ctApi.listEvents({ version_id: vid, actor_id: eventActor.value.trim() || undefined, limit: 30 }),
      ctApi.listBasis({ version_id: vid, claim_id: basisClaim.value.trim() || undefined, limit: 30 }),
    ])
    signs.value = await Promise.all(sRes.items.map((s) => ctApi.getSign(str(s, 'id')).catch(() => s)))
    events.value = await Promise.all(eRes.items.map((e) => ctApi.getEvent(str(e, 'id')).catch(() => e)))
    basisList.value = await Promise.all(bRes.items.map((b) => ctApi.getBasis(str(b, 'id')).catch(() => b)))
  } catch (err) {
    loadError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
    version.value = null
    contract.value = null
    signs.value = []
    events.value = []
    basisList.value = []
  } finally {
    loading.value = false
  }
}

async function loadVersion() {
  await loadSides()
}

async function loadByInput() {
  const raw = versionFilter.value.trim()
  if (!raw) {
    ElMessage.warning('请输入版本 version_id')
    return
  }
  versionId.value = raw
  await loadSides()
}

async function refreshAll() {
  if (versionId.value) await loadSides()
}

function openRegister() {
  if (!version.value) return
  if (!ctx.canDo('ct.sign.register')) {
    ElMessage.warning(ctx.decisionOf('ct.sign.register').reason)
    return
  }
  registerError.value = ''
  registerForm.side = '甲方'
  registerForm.signer = ''
  registerForm.channel = 'offline'
  registerForm.evidenceId = ''
  registerForm.signedAtLocal = ''
  registerVisible.value = true
}

function toRfc3339(localValue: string): string {
  const t = localValue.trim()
  if (!t) return ''
  if (/(?:Z|[+-]\d{2}:?\d{2})$/i.test(t)) return t
  const withSec = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(t) ? `${t}:00` : t
  return `${withSec}+08:00`
}

async function submitRegister() {
  registerError.value = ''
  const v = version.value
  if (!v) return
  if (str(v, 'state') !== 'locked') {
    registerError.value = '仅锁定送签版本允许签署（SM0303-1-A03 通过后 locked；服务端返回 422 03_004_SIGNATURE）。'
    return
  }
  const built = buildSignBody({
    side: registerForm.side,
    signer: registerForm.signer,
    channel: registerForm.channel,
    evidenceId: registerForm.evidenceId,
    signedAt: toRfc3339(registerForm.signedAtLocal),
  })
  if (!built.ok) {
    registerError.value = built.error || '表单校验未通过'
    return
  }
  saving.value = true
  try {
    const id = str(v, 'id')
    await ctx.runWrite({
      ruleId: 'ct.sign.register',
      resource: 'ct-version',
      id,
      row: v,
      localBody: { state: v.state, revision: v.revision },
      send: (ver) => ctApi.registerSignature(id, built.body, ver),
      successText: '签署凭证已登记（SM0306-1-A01 签署；首签驱动 SM0302-1-A01 unsigned→partial）',
      throwOnError: true,
    })
    registerVisible.value = false
    await refreshAll()
  } catch (err) {
    registerError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  } finally {
    saving.value = false
  }
}

function openCheck(sign: Row, opt: SignDecisionOption) {
  if (opt.disabledReason) {
    ElMessage.warning(opt.disabledReason)
    return
  }
  checkDialog.sign = sign
  checkDialog.option = opt
  checkDialog.visible = true
}

async function submitCheck(payload: B3ActionPayload) {
  const sign = checkDialog.sign
  const opt = checkDialog.option
  if (!sign || !opt) return
  const built = buildCheckBody({
    decision: opt.decision,
    evidenceId: payload.evidence_ids[0] || '',
    reason: payload.reason,
  })
  if (!built.ok) throw new Error(built.error || '表单校验未通过')
  const id = str(sign, 'id')
  const doneCheck = await ctx.runWrite({
    ruleId: 'ct.sign.check',
    resource: 'ct-party-sign',
    id,
    row: sign,
    localBody: { status: sign.status },
    labels: { status: '签署记录状态 status' },
    send: (ver) => ctApi.checkSignature(id, built.body, ver),
    successText: `签署记录已处理（decision=${opt.decision}）`,
    throwOnError: true,
    onSuccess: async () => {
      await refreshAll()
    },
  })
  if (doneCheck === undefined) throw new Error('__B3_VERSION_HANDLED__')
}

function openEvidence() {
  if (!version.value) return
  if (!ctx.canDo('ct.evidence.verify')) {
    ElMessage.warning(ctx.decisionOf('ct.evidence.verify').reason)
    return
  }
  evidenceDialog.conditionKey = conditions.value[0] || 'signed'
  evidenceDialog.proofId = ''
  evidenceDialog.receiptId = ''
  evidenceDialog.error = ''
  evidenceDialog.visible = true
}

async function submitEvidence() {
  evidenceDialog.error = ''
  const v = version.value
  if (!v) return
  const built = buildEvidenceBody({
    conditionKey: evidenceDialog.conditionKey,
    proofId: evidenceDialog.proofId,
    receiptId: evidenceDialog.receiptId,
  })
  if (!built.ok) {
    evidenceDialog.error = built.error || '表单校验未通过'
    return
  }
  try {
    const id = str(v, 'id')
    const res = await ctx.runWrite<Row>({
      ruleId: 'ct.evidence.verify',
      resource: 'ct-version',
      id,
      row: v,
      localBody: { state: v.state, revision: v.revision },
      send: (ver) => ctApi.verifyEvidence(id, built.body, ver),
      throwOnError: true,
    })
    if (res === undefined) throw new Error('__B3_VERSION_HANDLED__')
    if (res.ready === true) {
      ElMessage.success('生效依据已核验：服务端返回 ready=true（仍需由有权限人员执行合同生效 SM0302-2-A03）')
    } else {
      ElMessage.warning('已记录生效依据，但服务端核验 ready=false（仍有生效条件未满足），当前不可生效')
    }
    evidenceDialog.visible = false
    await refreshAll()
  } catch (err) {
    evidenceDialog.error = describeB3Error(err as { status?: number; code?: string; message?: string })
  }
}

function openContractAction(option: B3ActionOption) {
  if (!contract.value) return
  if (!ctx.canDo(option.ruleId)) {
    ElMessage.warning(ctx.decisionOf(option.ruleId).reason)
    return
  }
  contractDialog.option = option
  contractDialog.visible = true
}

async function submitContractAction(payload: B3ActionPayload) {
  const option = contractDialog.option
  const c = contract.value
  if (!option || !c) return
  const built = buildActionBody({
    reason: payload.reason,
    evidenceText: payload.evidence_ids.join(','),
    approvalId: payload.approval_id || '',
    until: payload.until || '',
    conclusion: payload.conclusion || '',
  })
  if (!built.ok) throw new Error(built.error || '表单校验未通过')
  const id = str(c, 'id')
  const done = await ctx.runWrite({
    ruleId: option.ruleId,
    resource: 'ct-contract',
    id,
    row: c,
    localBody: { sign_state: c.sign_state, legal_state: c.legal_state, delivery_state: c.delivery_state },
    send: (ver) => ctApi.transition('ct-contract', id, option.act, built.body, ver),
    successText: `${option.label}成功（${option.act}）`,
    throwOnError: true,
    onSuccess: async () => {
      await refreshAll()
    },
  })
  if (done === undefined) throw new Error('__B3_VERSION_HANDLED__')
}

onMounted(async () => {
  if (!session.can('API-03-040')) {
    denied.value = true
    return
  }
  const contractId = typeof route.query.contract_id === 'string' ? route.query.contract_id : ''
  const vid = typeof route.query.version_id === 'string' ? route.query.version_id : ''
  try {
    if (contractId) {
      await loadVersionsForContract(contractId)
    } else if (vid) {
      versionFilter.value = vid
      versionId.value = vid
      await loadSides()
    } else {
      const res = await ctApi.listVersions({ limit: 20 })
      versions.value = res.items
    }
  } catch (err) {
    loadError.value = describeB3Error(err as { status?: number; code?: string; message?: string })
  }
})
</script>

<template>
  <div class="b3-page">
    <PageHeader
      title="签署及生效核验"
      ui-code="UI-03-04"
      description="线下签署归档 + 双人复核、生效条件与依据核验、状态凭据时间线"
      extra-meta="REQ-03-1.3 / API-03-004/005/011/015～021/040/041/046/052/053/058"
    />

    <el-alert v-if="denied" type="error" :closable="false" show-icon data-test="sign-denied" title="当前账号无签署记录访问权限（API-03-040），未发起任何业务请求。" />

    <el-card shadow="never" style="margin-bottom: 12px">
      <div class="b3-filters">
        <el-select v-model="versionId" placeholder="选择合同版本" data-test="sign-version-select" style="width: 300px" @change="loadVersion">
          <el-option v-for="v in versions" :key="String(v.id)" :label="`第 ${v.revision} 版 · ${versionLabel(v.state)} · ${String(v.id).slice(0, 8)}…`" :value="String(v.id)" />
        </el-select>
        <el-input v-model="versionFilter" placeholder="或输入 version_id" class="mono" data-test="sign-version-input" style="width: 280px" />
        <el-button type="primary" data-test="sign-load-version" @click="loadByInput">加载版本</el-button>
        <el-input v-model="signFilter.evidenceId" placeholder="签署 evidence_id" class="mono" style="width: 220px" />
        <el-select v-model="signFilter.status" placeholder="签署状态" clearable style="width: 130px">
          <el-option v-for="s in ['pending', 'signed', 'returned', 'review']" :key="s" :label="signStatusLabel(s)" :value="s" />
        </el-select>
        <el-input v-model="eventActor" placeholder="事件 actor_id" class="mono" style="width: 200px" />
        <el-input v-model="basisClaim" placeholder="依据 claim_id" class="mono" style="width: 200px" />
        <el-button data-test="sign-search" @click="loadSides">刷新</el-button>
      </div>
    </el-card>

    <VersionConflictCard :info="ctx.conflict.value" @close="ctx.conflict.value = null" />

    <el-alert v-if="loadError" type="error" :closable="false" show-icon :title="loadError" style="margin-bottom: 12px" data-test="sign-load-error" />
    <el-alert v-if="!versionId && !denied" type="info" :closable="false" show-icon title="请选择或输入合同版本 version_id（可从合同台账进入本页，自动定位锁定/生效版本）。" style="margin-bottom: 12px" />

    <template v-if="version">
      <el-card v-loading="loading" shadow="never" style="margin-bottom: 12px" data-test="sign-version-card">
        <template #header>
          <div class="actions-row" style="justify-content: space-between">
            <strong>合同版本与状态（第 {{ version.revision }} 版）</strong>
            <div class="actions-row">
              <el-tag :type="b3Tone(version.state)" data-test="sign-version-state">{{ versionLabel(version.state) }}</el-tag>
              <el-tag type="info">版本 row_version v{{ version.row_version }}</el-tag>
            </div>
          </div>
        </template>
        <div v-if="band.length" class="b3-status-band" style="margin-bottom: 10px">
          <div v-for="b in band" :key="b.key" class="b3-status-cell">
            <span class="muted" style="font-size: 12px">{{ b.label }}</span>
            <el-tag :type="b.tone" :data-test="`sign-band-${b.key}`">{{ b.value }}</el-tag>
          </div>
          <div v-if="contract" class="b3-status-cell">
            <span class="muted" style="font-size: 12px">合同 row_version</span>
            <el-tag type="info">v{{ contract.row_version }}</el-tag>
          </div>
        </div>

        <div class="actions-row" style="margin-bottom: 10px">
          <el-button
            v-if="ctx.canDo('ct.sign.register')"
            type="primary"
            size="small"
            data-test="sign-register"
            :disabled="version.state !== 'locked'"
            @click="openRegister"
          >
            登记签署凭证
          </el-button>
          <span v-if="version.state !== 'locked'" class="b3-inline-reason">仅锁定送签版本允许签署（当前：{{ versionLabel(version.state) }}；服务端返回 422 03_004_SIGNATURE）。</span>
          <span class="b3-inline-reason" data-test="sign-esign-hint">{{ FUEL_NOT_OPEN }}</span>
        </div>

        <h3 class="b3-h3">签署双方并排（ct_party_sign，SM0306-1 / 双人复核 A1）</h3>
        <el-table :data="signs" size="small" border data-test="sign-table">
          <el-table-column label="签署方" width="90"><template #default="{ row }">{{ row.side === 'buyer' ? '乙方' : row.side === 'seller' ? '甲方' : row.side || '—' }}</template></el-table-column>
          <el-table-column prop="attempt" label="轮次" width="70" />
          <el-table-column prop="signer" label="签署人" min-width="140" />
          <el-table-column label="方式" width="90"><template #default="{ row }">{{ row.channel === 'offline' ? '线下' : row.channel || '—' }}</template></el-table-column>
          <el-table-column label="状态" width="90">
            <template #default="{ row }"><el-tag size="small" :type="b3Tone(row.status)" :data-test="`sign-status-${row.id}`">{{ signStatusLabel(row.status) }}</el-tag></template>
          </el-table-column>
          <el-table-column label="签署时刻" min-width="160"><template #default="{ row }">{{ textOrMasked(row.signed_at) }}</template></el-table-column>
          <el-table-column label="签署件" min-width="140"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.evidence_id }}</span></template></el-table-column>
          <el-table-column label="复核人 checked_by" min-width="140"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.checked_by ? String(row.checked_by).slice(0, 8) + '…' : '—' }}</span></template></el-table-column>
          <el-table-column label="操作（拒签/复核）" min-width="240">
            <template #default="{ row }">
              <div class="actions-row">
                <template v-for="dec in signatureDecisionActions(row, { isContractOwner, isRegistrant: registrantAccountBySign[row.id] === me?.account_id })" :key="dec.decision">
                  <el-button
                    v-if="ctx.canDo('ct.sign.check')"
                    size="small"
                    :type="dec.danger ? 'danger' : 'primary'"
                    plain
                    :disabled="Boolean(dec.disabledReason)"
                    :data-test="`sign-decision-${dec.decision}-${row.id}`"
                    @click="openCheck(row, dec)"
                  >
                    {{ dec.label }}
                  </el-button>
                </template>
              </div>
              <div v-for="dec in signatureDecisionActions(row, { isContractOwner, isRegistrant: registrantAccountBySign[row.id] === me?.account_id })" :key="`r-${dec.decision}`">
                <span v-if="dec.disabledReason" class="b3-inline-reason" :data-test="`sign-dual-reason-${row.id}`">{{ dec.disabledReason }}</span>
              </div>
            </template>
          </el-table-column>
        </el-table>
        <p v-if="!signs.length" class="muted" style="font-size: 12px" data-test="sign-empty">暂无签署记录</p>
        <p class="muted" style="font-size: 12px" data-test="sign-dual-policy-note">
          双人复核（B3-QA-01）：复核人不得为合同经办人或该记录签署登记人；自复核/登记人自复核被拒返回 409 03_011_SIGN_STATE。齐签前双方签署记录均须 signed 且经双人复核（复核人非经办人且非登记人），否则禁止齐签并返回 409 03_015_GUARD。文件未就绪时禁用上传（TBD-42）。
        </p>

        <h3 class="b3-h3">生效条件清单与生效依据（API-03-005 / 046）</h3>
        <div class="actions-row" style="margin-bottom: 8px">
          <el-tag v-for="c in conditions" :key="c" type="info" data-test="sign-condition">{{ c }}</el-tag>
          <el-tag type="info">mode：{{ (version.effective_rule as Row)?.mode || 'all' }}</el-tag>
          <el-button v-if="ctx.canDo('ct.evidence.verify')" size="small" type="primary" plain data-test="sign-verify-evidence" @click="openEvidence">核验生效依据</el-button>
        </div>
        <el-table :data="basisList" size="small" border data-test="sign-basis">
          <el-table-column prop="condition_key" label="条件编号" min-width="120" />
          <el-table-column label="依据金额" min-width="110"><template #default="{ row }"><span class="mono">{{ moneyOrMasked(row.amount) }}</span></template></el-table-column>
          <el-table-column label="核验时间" min-width="160"><template #default="{ row }">{{ row.checked_at || '—' }}</template></el-table-column>
          <el-table-column label="证明材料" min-width="150"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.evidence_id || '—' }}</span></template></el-table-column>
          <el-table-column label="预收 claim_id" min-width="150"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.claim_id || '—（B4 预收未接入）' }}</span></template></el-table-column>
        </el-table>
        <p v-if="!basisList.length" class="muted" style="font-size: 12px" data-test="sign-basis-empty">暂无生效依据</p>
        <el-alert
          v-if="firstPaymentGateInfo.applies && firstPaymentGateInfo.blocked"
          type="warning"
          :closable="false"
          show-icon
          :title="firstPaymentGateInfo.reason"
          style="margin: 8px 0"
          data-test="sign-first-payment-gate"
        />
        <p class="muted" style="font-size: 12px">
          首款到账门槛（B3-QA-02）：首款条件必须提供 B4 已认领预收款 receipt_id（fin_claim approved、归属客户/合同一致、金额不低于约定首款）；无 receipt_id、认领金额不足或归属不符一律 422 03_005_BASIS；B4 未接入时如实阻断（不 ready、不生效、不成交、不生成履约待办），不显示可生效，也不得手填到账/核销结论。
        </p>

        <h3 class="b3-h3">合同主档签署/效力动作（SM0302-1 / SM0302-2；与 UI-03-02 同一动作码）</h3>
        <div class="actions-row" data-test="sign-contract-actions">
          <div v-for="opt in contractOpts" :key="opt.act" class="b3-action-item">
            <el-button
              v-if="ctx.canDo(opt.ruleId)"
              size="small"
              :type="opt.danger ? 'danger' : 'primary'"
              plain
              :disabled="Boolean(opt.disabledReason)"
              :data-test="`sign-contract-${opt.act}`"
              @click="openContractAction(opt)"
            >
              {{ opt.label }}
            </el-button>
            <span v-if="opt.disabledReason" class="b3-inline-reason" :data-test="`sign-contract-reason-${opt.act}`">{{ opt.disabledReason }}</span>
            <span v-else-if="opt.needsApproval === 'required'" class="b3-inline-reason" :data-test="`sign-approval-hint-${opt.act}`">
              需已通过审批单（审批中心 B5）；无审批凭据暂不能办理，不伪造通过。
            </span>
          </div>
        </div>
        <p class="muted" style="font-size: 12px">
          合同当前：签署 {{ signLabel(contract?.sign_state) }} / 法律 {{ legalLabel(contract?.legal_state) }}；签齐进入待生效不记成交、不触发赢单；生效须待生效且日期/首款/约定凭据满足（首款门槛未满足 422 03_005_BASIS，其余未满足 409 03_019_GUARD；齐签缺双人复核 409 03_015_GUARD）。
        </p>

        <h3 class="b3-h3">状态凭据时间线（ct_event，API-03-041 / 053）</h3>
        <el-table :data="events" size="small" border data-test="sign-events">
          <el-table-column label="事件键" min-width="190"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.event_key }}</span></template></el-table-column>
          <el-table-column prop="kind" label="类型" min-width="110" />
          <el-table-column label="迁移" min-width="170"><template #default="{ row }">{{ row.from_state || '—' }} → {{ row.to_state || '—' }}</template></el-table-column>
          <el-table-column prop="dimension" label="维度" width="90" />
          <el-table-column label="发生时间" min-width="160"><template #default="{ row }">{{ row.occurred_at || '—' }}</template></el-table-column>
          <el-table-column label="操作者" min-width="130"><template #default="{ row }"><span class="mono" style="font-size: 11px">{{ row.actor_id ? String(row.actor_id).slice(0, 8) + '…' : '系统/—' }}</span></template></el-table-column>
        </el-table>
        <p v-if="!events.length" class="muted" style="font-size: 12px" data-test="sign-events-empty">暂无状态凭据</p>

        <el-alert type="info" :closable="false" show-icon :title="TBD_40_CONFIRM_NOTE" style="margin-top: 10px" data-test="sign-tbd40-note" />
      </el-card>
    </template>

    <el-card shadow="never">
      <template #header><strong>顺延与禁用能力说明（不冒充已实现）</strong></template>
      <div class="b3-deferred-list">
        <div v-for="f in DEFERRED_FEATURES" :key="f.key" class="b3-deferred-item">
          <el-button size="small" disabled :data-test="`sign-deferred-${f.key}`">{{ f.label }}（未开放）</el-button>
          <span class="muted">{{ f.reason }}</span>
        </div>
      </div>
    </el-card>

    <el-dialog v-model="registerVisible" title="登记签署凭证（API-03-004，线下签署归档）" width="620px" style="max-width: calc(100vw - 32px)">
      <el-alert v-if="registerError" type="error" :closable="false" show-icon :title="registerError" style="margin-bottom: 12px" data-test="sign-form-error" />
      <el-form label-position="top">
        <div class="b3-grid-2">
          <el-form-item label="签署方 side" required>
            <el-select v-model="registerForm.side" data-test="sign-side">
              <el-option label="甲方（seller）" value="甲方" />
              <el-option label="乙方（buyer）" value="乙方" />
            </el-select>
          </el-form-item>
          <el-form-item label="签署方式 channel" required>
            <el-select v-model="registerForm.channel" data-test="sign-channel">
              <el-option label="线下（offline）" value="offline" />
              <el-option label="电子（未启用）" value="electronic" disabled />
            </el-select>
          </el-form-item>
          <el-form-item label="实际签署人 signer（≤100）" required>
            <el-input v-model="registerForm.signer" maxlength="100" data-test="sign-signer" />
          </el-form-item>
          <el-form-item label="签署时刻 signed_at" required>
            <el-input v-model="registerForm.signedAtLocal" type="datetime-local" data-test="sign-signed-at" />
          </el-form-item>
        </div>
        <el-form-item label="签署件 evidence_id（sys_file ready UUID）" required>
          <el-input v-model="registerForm.evidenceId" class="mono" data-test="sign-evidence" />
        </el-form-item>
        <p class="muted" style="font-size: 12px; margin: 0">
          电子签约未启用，仅可线下签署归档；复核人不得为合同经办人或该记录签署登记人（违反返回 409 03_011_SIGN_STATE）。当前账号{{ isContractOwner ? '为合同经办人，不能复核该合同签署记录' : '非合同经办人，仍不可复核本人登记的记录' }}。
        </p>
      </el-form>
      <template #footer>
        <el-button :disabled="saving" @click="registerVisible = false">取消</el-button>
        <el-button type="primary" :loading="saving" data-test="sign-submit" @click="submitRegister">登记签署凭证</el-button>
      </template>
    </el-dialog>

    <el-dialog v-model="evidenceDialog.visible" title="核验生效依据（API-03-005）" width="560px" style="max-width: calc(100vw - 32px)">
      <el-alert v-if="evidenceDialog.error" type="error" :closable="false" show-icon :title="evidenceDialog.error" style="margin-bottom: 12px" data-test="sign-evidence-error" />
      <el-form label-position="top">
        <el-form-item label="约定条件编号 condition_key（来自 effective_rule）" required>
          <el-select v-model="evidenceDialog.conditionKey" allow-create filterable data-test="sign-evidence-condition">
            <el-option v-for="c in conditions" :key="c" :label="c" :value="c" />
          </el-select>
        </el-form-item>
        <el-form-item label="证明材料 proof_id（sys_file ready UUID）" required>
          <el-input v-model="evidenceDialog.proofId" class="mono" data-test="sign-evidence-proof" />
        </el-form-item>
        <el-alert
          v-if="evidenceNeedsReceipt"
          type="warning"
          :closable="false"
          show-icon
          title="首款到账门槛：必须提供 B4 已认领预收款 receipt_id（fin_claim approved、归属客户/合同一致、金额不低于约定首款）；无 receipt_id、认领金额不足或归属不符一律 422 03_005_BASIS；B4 未接入时如实阻断，不 ready、不生效、不成交（不显示可生效）。"
          style="margin-bottom: 10px"
          data-test="sign-first-payment-block"
        />
        <el-form-item :label="evidenceNeedsReceipt ? '已认领预收款 receipt_id（首款到账条件必填）' : '已认领预收款 receipt_id（非首款条件可留空）'" :required="evidenceNeedsReceipt">
          <el-input v-model="evidenceDialog.receiptId" class="mono" data-test="sign-evidence-receipt" />
          <div class="muted" style="font-size: 12px; margin-top: 6px">首款到账需 receipt_id 为 B4 已认领预收款（fin_claim，TBD-53）；缺失/金额不足/归属不符服务端返回 422 03_005_BASIS；B4 未接入时如实标阻断，不得手填到账结论。</div>
        </el-form-item>
      </el-form>
      <template #footer>
        <el-button @click="evidenceDialog.visible = false">取消</el-button>
        <el-button type="primary" data-test="sign-evidence-submit" @click="submitEvidence">核验并记录依据</el-button>
      </template>
    </el-dialog>

    <B3ActionDialog
      v-if="checkDialog.option"
      v-model="checkDialog.visible"
      :title="`签署记录：${checkDialog.option.label}（API-03-011）`"
      :action-label="checkDialog.option.label"
      :target-summary="checkDialog.sign ? `${checkDialog.sign.side === 'buyer' ? '乙方' : '甲方'} · ${checkDialog.sign.signer} · 第 ${checkDialog.sign.attempt} 轮` : ''"
      :impact-text="`decision=${checkDialog.option.decision}；${checkDialog.option.danger ? '退回/拒签后须重新登记或发起复核。' : '写入复核人 checked_by 并记录审计。'}`"
      :danger="checkDialog.option.danger"
      :needs-evidence="true"
      evidence-hint="复核依据 evidence_id 必填（sys_file ready UUID）；复核说明 reason 必填 1~500 字。"
      :submit="submitCheck"
    />

    <B3ActionDialog
      v-if="contractDialog.option"
      v-model="contractDialog.visible"
      :title="`${contractDialog.option.label}（合同主档）`"
      :action-label="contractDialog.option.label"
      :target-summary="contract ? `合同 ${contract.contract_no} · ${contract.title}` : ''"
      :impact-text="contractDialog.option.danger ? '危险动作：将变更合同状态并写审计与状态凭据。' : '将按当前状态执行精确动作码；成功后以服务端回读为准。'"
      :danger="contractDialog.option.danger"
      :reason-default="contractDialog.option.reasonDefault"
      :needs-evidence="Boolean(contractDialog.option.needsEvidence)"
      :evidence-hint="contractDialog.option.evidenceHint || ''"
      :needs-evidence-or-conclusion="Boolean(contractDialog.option.needsEvidenceOrConclusion)"
      :needs-approval="contractDialog.option.needsApproval || 'none'"
      :approval-hint="contractDialog.option.approvalHint || ''"
      :needs-until="Boolean(contractDialog.option.needsUntil)"
      :needs-conclusion="Boolean(contractDialog.option.needsConclusion)"
      :submit="submitContractAction"
    />
  </div>
</template>
