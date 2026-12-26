<script setup lang="ts">
import { computed } from 'vue'
import { ApiClientError } from '@/lib/http'

const props = defineProps<{
  error: unknown | null
  title?: string
}>()

const emit = defineEmits<{
  retry: []
  refresh: []
  clear: []
}>()

interface ViewInfo {
  code: string
  message: string
  status?: number
  requestId?: string
  issues: Array<{ field?: string; message: string }>
  kind: 'stale' | 'version_required' | 'key_conflict' | 'forbidden' | 'not_found' | 'business' | 'network'
  hint: string
  displayMessage: string
}

const info = computed<ViewInfo | null>(() => {
  const err = props.error
  if (!err) return null
  if (err instanceof ApiClientError) {
    let kind: ViewInfo['kind'] = 'business'
    let hint = ''
    if (err.status === 412 || err.code === 'STALE_VERSION') {
      kind = 'stale'
      hint = '对象在您编辑期间已被他人更新（If-Match 版本冲突）。系统不会自动覆盖：请刷新最新数据，核对后重新确认。'
    } else if (err.status === 428 || err.code === 'VERSION_REQUIRED') {
      kind = 'version_required'
      hint = '缺少原版本号 If-Match。请点击“刷新版本”重新读取最新 row_version 后再提交。'
    } else if (err.status === 409 && err.code === 'KEY_CONFLICT') {
      kind = 'key_conflict'
      hint = '同一幂等键被用于不同请求内容（该请求已在历史请求中被处理或拒绝）。若确认上一笔已落库请勿重复提交；若需作为一笔新业务提交，请点“新起一笔（更换幂等键）”。'
    } else if (err.status === 403) {
      kind = 'forbidden'
      hint = '当前角色/数据范围无权执行该操作或读取该对象（服务端逐对象鉴权拒绝）。请核对权限点或切换账号，无需反复重试。'
    } else if (err.status === 404) {
      kind = 'not_found'
      hint = '该记录不存在或您无权查看（可能已被处理或不在当前主体范围）。请核对对象编号与当前主体范围。'
    } else if (err.status === 0) {
      kind = 'network'
      hint = '网络异常或响应超时：无法确认请求是否已在服务端落库。请点击“重试”沿用原幂等键确认结果，切勿更换幂等键重复建单。'
    } else if (err.code === '06_024_STATE') {
      hint = '计划当前状态不可取消：仅待触发（waiting）计划支持取消（SM0602-1-A02 / API-06-024）；已入账（booked）或已取消计划不可取消，请刷新计划列表核对最新状态。'
    } else if (err.code === '06_024_GUARD') {
      hint = '计划取消前置条件未满足：须已存在更高修订号且状态为 active/replaced 的已生效版本（locked/draft 不算已生效）或合同已终止/作废（terminated/void），且该计划尚未生成应收。未发生状态变更，原因草稿已保留。'
    } else if (err.code === '06_023_STATE') {
      hint = '当前业务动作码与目标状态不匹配（计划入账仅支持 waiting → booked 的 sm0602-1-a01，计划取消仅支持 sm0602-1-a02），请刷新列表核对最新状态后重试。'
    } else if (err.code === '06_001_PLAN_SUM') {
      hint = '分期计划合计与合同非浮动标的合计不一致。请调整各行金额使差额为 0.00，当前表单内容已为您保留。'
    } else if (err.code === '06_001_PLAN_CONFLICT') {
      hint = '存在重复期次或本版本已有同期次有效计划，请检查期次编号。'
    } else if (err.code === '06_022_GUARD' || err.code === '06_022_EVIDENCE') {
      hint = '期间存在未清异常事项，须填写通过核验的关账审批单（approval_id）或处理未清事项后再关账。'
    } else if (err.code === '06_007_PAYER_PROOF') {
      hint = '付款方与客户名称不一致（代付），请上传关系证明文件后再提交。'
    } else if (err.code === '06_007_CLAIM_EXCESS' || err.code === '06_007_OVER' || err.code === '06_007_OVER_CLAIM') {
      hint = '认领金额超过该笔到账剩余可申请额度，请刷新到账与占用明细后调整金额。'
    } else if (err.code === '06_008_AR_EXCESS' || err.code === '06_008_SCOPE_MIXED' || err.code === '06_008_OVER') {
      hint = '核销金额超过认领可用余额或应收未收余额，或含跨客户/跨主体应收。请重载最新余额后调整分配，草稿已保留。'
    } else if (err.code === '06_008_APPROVAL') {
      hint = '跨合同抵扣（含客户预收 contract_id 为空核销到任意合同）必须提供有效 cross_contract 审批单。审批单校验未通过（缺失、绑定不符、版本变化或已消费均拒绝）：须为当前操作人申请、已批准未消费、非本人复核，且绑定 resource=fin_allocation、action=cross_contract、object_id=认领ID、source_version=认领当前 row_version。'
    } else if (err.code === '06_028_GUARD' || err.code === '06_029_GUARD') {
      hint = '核实/驳回前置不满足（如申请人自审、凭证或余额无效），请确认由非申请人的复核人操作。'
    } else if (err.code === '06_030_GUARD') {
      hint = '该认领存在未结净核销、冻结或退款，无法撤销。请先完成反核销并处理相关退款后再撤销认领。'
    } else if (err.code === '06_009_REVERSAL_EXCESS') {
      hint = '累计冲回金额超过原核销单剩余可冲金额，请刷新原核销单后调整冲回正金额。'
    } else if (err.code === '06_021_DUPLICATE' || err.code === '06_021_CONSTRAINT') {
      hint = '同主体财务期间不可重复开始日期或区间重叠，请调整起止日期。'
    } else if (err.code === '06_005_BANK_FORMAT') {
      hint = '文件列不匹配，请按标准模板列名整理后重新上传：交易日期、交易号、付款方、金额、币种、用途。'
    } else if (err.code === '06_009_APPROVAL') {
      hint = '反核销审批单校验未通过：须已批准未消费、当前操作人提交、复核人非本人且有权复核，绑定 resource=fin_allocation、action=reverse、object_id=原核销单ID、source_version=原单当前 row_version。'
    } else if (err.code === '06_008_PERIOD' || err.code === '06_009_PERIOD') {
      hint = '记账期间无效或已关闭：请改选状态为 open 的开放期间（分配核销要求期间主体与认领主体一致）。'
    } else if (err.code === '06_003_REVERSE_FIRST') {
      hint = '调整后金额低于已核销额，请先在「核销分配与冲正」完成反核销释放已核销金额后再办理调整。'
    } else if (err.code === '06_003_PERIOD_LOCKED' || err.code === '06_006_PERIOD_LOCKED') {
      hint = '目标入账期间已关闭锁定，请选择当前开放期间办理（已关期间不改原凭证）。'
    } else if (err.code === '06_004_AR_SETTLED') {
      hint = '该应收已结清或未收余额为 0，不可再登记催收承诺。'
    } else if (err.code === '06_006_TRADE_DUP') {
      hint = '同一资金账户下该银行交易号已存在，请勿重复登记到账。'
    } else if (err.code === '06_014_GUARD') {
      hint = '同主体、客户、币种、期间存在重叠活动对账单；如需更正已发布账单请走「替代」生成新版（先发布新版再替代旧版）。'
    } else if (err.code === '06_014_STATEMENT_GAP') {
      hint = '本次重建账期与历史活动版本区间不一致且未声明 previous_id；已保留表单，请核对账期或改用替代向导。'
    } else if (err.code === '06_014_SAME_RANGE') {
      hint = '替代新版的账期须与旧版 starts_on / ends_on 完全一致。'
    } else if (err.code === '06_035_STATE' || err.code === '06_035_STATE/GUARD') {
      hint = '仅草稿（draft）可定版；请刷新详情核对当前状态，禁止重复发布或改动已发布快照。'
    } else if (err.code === '06_036_STATE' || err.code === '06_036_STATE/GUARD') {
      hint = '仅异议中（disputed）账单可执行解决；当前状态不允许该动作。'
    } else if (err.code === '06_036_GUARD') {
      hint = '仍有未解决（open/processing）异议或账务等式不平；请先逐条答复全部异议并核对期初至期末等式。'
    } else if (err.code === '06_037_STATE' || err.code === '06_037_STATE/GUARD') {
      hint = '当前账单状态不允许替代（仅 published / disputed / confirmed 可替代，replaced 为终态）。'
    } else if (err.code === '06_037_GUARD') {
      hint = '须先发布替代新版（存在 revision 更高、previous_id 指向本版且已有 publish 凭据的新版）后才能替代旧版；请按「先发布新版再替代旧版」顺序操作。'
    } else if (err.code === '06_038_STATE' || err.code === '06_038_STATE/GUARD') {
      hint = '仅待处理（open）异议可接办，可能已被他人接办，请刷新异议列表核对最新状态。'
    } else if (err.code === '06_039_STATE' || err.code === '06_039_STATE/GUARD') {
      hint = '仅处理中（processing）异议可答复。'
    } else if (err.code === '06_039_GUARD') {
      hint = '无权答复该异议：仅当前处理人、申请人所属客户财务负责人或财务负责人可答复。'
    } else if (err.code === '06_018_OLD_REVISION') {
      hint = '账单已发布新版本或已被替代，请阅读最新版本后重新确认。'
    } else if (err.code === '06_018_DISPUTE_OPEN') {
      hint = '存在未处理异议，须先处理完毕再确认。'
    } else if (err.code === '06_016_STATEMENT_HIDDEN') {
      hint = '该对账单当前不可查看或不在您的授权范围内（草稿与跨客户账单均按此口径处理）。'
    } else if (err.code === '06_015_STATEMENT_SCOPE') {
      hint = '超出当前企业授权法人范围。'
    } else if (err.code === 'INVALID_FIELD') {
      hint = '请求字段格式、长度、金额精度或引用范围不符合接口约束，请按下方字段错误逐项修正。'
    } else if (err.code.endsWith('_CURSOR')) {
      hint = '分页游标已过期或非法，请回到第一页重新加载。'
    } else if (err.code.endsWith('_FILTER')) {
      hint = '筛选条件取值超出接口白名单或格式不符，已保留当前筛选输入供修正。'
    }
    return {
      code: err.code,
      message: err.message,
      displayMessage: err.status === 404 ? '该记录不存在或您无权查看（可能已被处理或不在当前主体范围）' : err.message,
      status: err.status,
      requestId: err.requestId,
      issues: (Array.isArray(err.issues) ? err.issues : []).map((i) => ({
        field: i.field,
        message: i.message || i.code || '',
      })),
      kind,
      hint,
    }
  }
  return {
    code: 'UNKNOWN',
    message: err instanceof Error ? err.message : String(err || '未知错误'),
    displayMessage: err instanceof Error ? err.message : String(err || '未知错误'),
    issues: [],
    kind: 'business',
    hint: '',
  }
})
</script>

<template>
  <div v-if="info" class="fin-error" data-testid="fin-error-alert" :data-code="info.code" :data-kind="info.kind">
    <el-alert
      :type="info.kind === 'stale' ? 'warning' : 'error'"
      :closable="true"
      show-icon
      @close="emit('clear')"
    >
      <template #title>
        <span v-if="title">{{ title }}：</span>{{ info.code }}<span v-if="info.status">（HTTP {{ info.status }}）</span> — {{ info.displayMessage }}
      </template>
      <div class="fin-error-body">
        <p v-if="info.hint" class="hint">{{ info.hint }}</p>
        <ul v-if="info.issues.length" class="issues">
          <li v-for="(it, i) in info.issues" :key="i">
            <code v-if="it.field">{{ it.field }}</code> {{ it.message }}
          </li>
        </ul>
        <div class="meta">
          <span v-if="info.requestId">请求编号（request_id）：<code class="mono">{{ info.requestId }}</code></span>
          <el-space class="actions">
            <el-button v-if="info.kind === 'stale' || info.kind === 'version_required'" size="small" type="primary" plain data-testid="error-refresh" @click="emit('refresh')">
              刷新最新版本数据
            </el-button>
            <el-button v-if="info.kind === 'key_conflict' || info.kind === 'network'" size="small" type="primary" data-testid="error-retry" @click="emit('retry')">
              重试（沿用原幂等键）
            </el-button>
          </el-space>
        </div>
      </div>
    </el-alert>
  </div>
</template>

<style scoped>
.fin-error {
  margin: 8px 0;
}
.fin-error-body p {
  margin: 6px 0;
}
.hint {
  color: var(--el-text-color-primary);
}
.issues {
  margin: 4px 0;
  padding-left: 18px;
}
.meta {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: center;
  justify-content: space-between;
  font-size: 12px;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
</style>
