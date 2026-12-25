<script setup lang="ts">
import { computed, reactive, ref } from 'vue'
import type { Row } from '@/lib/b2Types'
import { availableTicketActions, isUuid, validateReason, type TicketActionButtonSpec } from '@/lib/ticketLogic'
import { getSvc, postTicketAction } from '@/lib/apiTicket'
import { useSessionStore } from '@/stores/session'
import { useTicketContext } from '@/composables/ticketContext'
import { TICKET_STATUS_LABELS } from '@/lib/ticketCatalog'

const props = withDefaults(defineProps<{
  ticket: Row | null
  compact?: boolean
}>(), { compact: false })

const emit = defineEmits<{ done: [] }>()
const session = useSessionStore()
const ctx = useTicketContext()

const buttons = computed(() =>
  availableTicketActions(session.me, props.ticket ? { status: String(props.ticket.status || ''), owner_id: props.ticket.owner_id } : null, ctx.deniedRules),
)
const dialogVisible = ref(false)
const current = ref<TicketActionButtonSpec | null>(null)
const form = reactive({ reason: '', receiverId: '', approvalId: '' })
const formError = ref('')

const statusText = computed(() => props.ticket ? (TICKET_STATUS_LABELS[String(props.ticket.status)] || String(props.ticket.status || '')) : '')

function openAction(b: TicketActionButtonSpec) {
  if (b.disabled || !props.ticket) return
  current.value = b
  form.reason = b.routeCode === 'sm0505-1-a01' ? '核实权益覆盖，受理工单' : b.routeCode === 'sm0505-1-a02' ? '主办接单处理' : ''
  form.receiverId = ''
  form.approvalId = ''
  formError.value = ''
  dialogVisible.value = true
}

async function submitAction() {
  const b = current.value
  const t = props.ticket
  if (!b || !t) return
  const reasonErr = validateReason(form.reason, '办理原因')
  if (reasonErr) {
    formError.value = reasonErr
    return
  }
  if (b.routeCode === 'sm0505-1-a10') {
    if (!isUuid(form.receiverId.trim())) {
      formError.value = 'A10 重派必须指定在职接任人员 receiver_id（有效 UUID）'
      return
    }
  }
  formError.value = ''
  await ctx.runWrite<Row>({
    ruleId: b.ruleId,
    label: b.label,
    row: t,
    localCompare: { status: t.status },
    labels: { status: '工单状态', row_version: '工单版本 row_version' },
    refetch: () => getSvc('svc-ticket', String(t.id)),
    send: (version) =>
      postTicketAction(
        String(t.id),
        b.routeCode,
        {
          reason: form.reason.trim(),
          ...(form.approvalId.trim() ? { approval_id: form.approvalId.trim() } : {}),
          ...(b.routeCode === 'sm0505-1-a10' ? { receiver_id: form.receiverId.trim() } : {}),
        },
        version,
      ),
    successText: (res) => {
      const actual = String(res.action_code || b.actualCode || b.routeCode)
      if (res.status === 'cancelled') {
        return `${b.label}成功（实际动作码 ${actual}），工单已取消并释放权益占用`
      }
      return `${b.label}成功（实际动作码 ${actual}，新状态 ${TICKET_STATUS_LABELS[String(res.status)] || res.status}）`
    },
    onSuccess: () => {
      dialogVisible.value = false
      emit('done')
    },
  })
}

function routeCodeLabel(code: string): string {
  return code.replace('sm0505-1-', '').toUpperCase()
}
</script>

<template>
  <div class="ticket-action-bar" :data-status="String(ticket?.status || '')">
    <template v-if="buttons.length">
      <span v-for="b in buttons" :key="b.routeCode" class="action-item">
        <el-button
          :type="b.routeCode === 'sm0505-1-a11' ? 'danger' : 'primary'"
          :size="compact ? 'small' : 'default'"
          :plain="b.routeCode === 'sm0505-1-a11'"
          :disabled="b.disabled || ctx.busy.value"
          :data-test="`ticket-act-${b.routeCode}`"
          @click="openAction(b)"
        >
          {{ compact ? routeCodeLabel(b.routeCode) + ' · ' : '' }}{{ b.label }}
        </el-button>
        <span v-if="b.reason" class="action-reason" :data-test="`ticket-act-disabled-reason-${b.routeCode}`">{{ b.reason }}</span>
      </span>
    </template>
    <span v-else-if="ticket" class="no-action-hint" data-test="ticket-no-actions">
      当前状态「{{ statusText }}」下无可执行的按钮路由动作（A04～A09 由客户补充、提交方案或客户确认推进，不在此暴露）。
    </span>

    <el-dialog
      v-model="dialogVisible"
      :title="`${current?.label || '工单动作'} · ${ticket?.ticket_no || ''}`"
      width="520px"
      append-to-body
      data-test="ticket-action-dialog"
    >
      <el-form label-width="110px">
        <el-form-item label="当前状态">
          <span>{{ statusText }}（{{ ticket?.status }}）</span>
        </el-form-item>
        <el-form-item v-if="current?.routeCode === 'sm0505-1-a11'" label="取消映射">
          <el-alert type="warning" :closable="false" show-icon>
            请求发往 A11 路由（sm0505-1-a11），后端按当前状态自动映射实际动作码
            <b>{{ current?.actualCode }}</b>；取消成功后释放权益占用，后续重开不重复扣次。
          </el-alert>
        </el-form-item>
        <el-form-item v-if="current?.routeCode === 'sm0505-1-a01'" label="受理提示">
          <div class="tip">受理前须已有 covered 核权记录；否则服务端将返回 409 05_030_GUARD 如实拒绝。</div>
        </el-form-item>
        <el-form-item v-if="current?.routeCode === 'sm0505-1-a10'" label="接任人员 ID" required>
          <el-input v-model="form.receiverId" placeholder="在职接任员工 UUID（receiver_id）" data-test="action-receiver-input" />
        </el-form-item>
        <el-form-item label="办理原因" required>
          <el-input
            v-model="form.reason"
            type="textarea"
            :rows="3"
            maxlength="500"
            show-word-limit
            placeholder="填写办理原因（≤500 字，禁止包含密码/密钥/令牌）"
            data-test="action-reason-input"
          />
        </el-form-item>
        <el-form-item label="审批单号">
          <el-input v-model="form.approvalId" placeholder="可选：审批单 UUID（approval_id）" />
        </el-form-item>
      </el-form>
      <el-alert v-if="formError" type="error" :closable="false" show-icon :title="formError" data-test="action-local-error" />
      <template #footer>
        <el-button @click="dialogVisible = false">取消</el-button>
        <el-button type="primary" :loading="ctx.busy.value" data-test="action-confirm-btn" @click="submitAction">确认提交</el-button>
      </template>
    </el-dialog>
  </div>
</template>

<style scoped>
.ticket-action-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}
.action-item {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.action-reason {
  font-size: 12px;
  color: #909399;
}
.no-action-hint {
  font-size: 12px;
  color: #909399;
}
.tip {
  font-size: 12px;
  color: #606266;
  line-height: 1.5;
}
</style>
