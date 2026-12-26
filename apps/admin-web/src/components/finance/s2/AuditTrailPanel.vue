<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { ApiClientError } from '@/lib/http'
import { formatDateTime } from '@/lib/time'
import { listS2AuditTrail, type S2AuditItem } from '@/lib/apiFinanceS2'
import { finS2StatusMeta } from '@/lib/financeS2Rules'
import FinErrorAlert from '@/components/finance/FinErrorAlert.vue'

const props = defineProps<{
  objectType: string
  objectId: string
  /** 单据内嵌留痕字段（如审批单号、创建/更新时间、版本、付款人/凭证标记等）。 */
  embeddedTrail: Array<{ label: string; value: string }>
  /** 审计中相关对象类型（如退款单审计关联付款尝试），可选。 */
  relatedObjectTypes?: string[]
}>()

const loading = ref(false)
const error = ref<unknown | null>(null)
const items = ref<S2AuditItem[]>([])
const loaded = ref(false)

async function load() {
  if (!props.objectId) return
  loading.value = true
  error.value = null
  try {
    const res = await listS2AuditTrail(props.objectType, props.objectId, 50)
    items.value = res.items
    loaded.value = true
  } catch (err) {
    items.value = []
    error.value = err
  } finally {
    loading.value = false
  }
}

watch(
  () => `${props.objectType}:${props.objectId}`,
  () => {
    items.value = []
    loaded.value = false
    void load()
  },
  { immediate: false },
)

onMounted(() => {
  void load()
})

function formatJsonShort(val: unknown): string {
  if (val === null || val === undefined || val === '') return '—'
  const text = typeof val === 'string' ? val : JSON.stringify(val)
  return text.length > 260 ? `${text.slice(0, 260)}…` : text
}

const forbidden = computed(() => error.value instanceof ApiClientError && error.value.status === 403)
</script>

<template>
  <section class="audit-panel" data-testid="audit-trail-panel">
    <div class="audit-head">
      <h4>审计与操作留痕（sys-audit）</h4>
      <el-button size="small" :loading="loading" data-testid="audit-refresh-btn" @click="load">刷新留痕</el-button>
    </div>

    <el-descriptions :column="1" border size="small" class="embedded-box" title="单据内嵌留痕字段（接口契约列）">
      <el-descriptions-item v-for="(row, i) in embeddedTrail" :key="i" :label="row.label">
        <span class="wrap-any">{{ row.value || '—' }}</span>
      </el-descriptions-item>
    </el-descriptions>

    <el-alert
      v-if="forbidden"
      type="warning"
      :closable="false"
      show-icon
      class="block-gap"
      title="当前角色未开放 sys_audit 审计查询权限（API 返回 403）"
      description="系统审计表仅对审计员与系统管理员默认开放。本页保留上方单据内嵌留痕与下方业务流水轨迹，不以空列表冒充无审计记录；完整审计可由审计员在审计页按对象 ID 检索。"
      data-testid="audit-403-notice"
    />
    <FinErrorAlert v-else :error="error" title="审计留痕加载失败" @clear="error = null" @retry="load" />

    <template v-if="!error">
      <div v-if="loaded && !items.length && !loading" class="empty-note" data-testid="audit-empty">该对象在 sys-audit 中暂无匹配留痕记录。</div>
      <el-table v-if="items.length" :data="items" size="small" border stripe max-height="280" data-testid="audit-table">
        <el-table-column label="时间" width="170">
          <template #default="{ row }">{{ formatDateTime(row.happened_at || row.created_at) }}</template>
        </el-table-column>
        <el-table-column prop="action" label="动作" width="170" show-overflow-tooltip />
        <el-table-column label="结果" width="90">
          <template #default="{ row }">
            <el-tag size="small" :type="finS2StatusMeta('audit_result', row.result).type">
              {{ finS2StatusMeta('audit_result', row.result).label }}
            </el-tag>
          </template>
        </el-table-column>
        <el-table-column label="操作者 / 追踪标识" min-width="190" show-overflow-tooltip>
          <template #default="{ row }">
            <div class="mono small">{{ row.actor_ref || row.account_id || '—' }}</div>
            <div class="mono small trace">trace: {{ row.trace_key || '—' }}</div>
          </template>
        </el-table-column>
        <el-table-column label="变更内容（changes）" min-width="260">
          <template #default="{ row }">
            <span class="wrap-any mono small">{{ formatJsonShort(row.changes) }}</span>
          </template>
        </el-table-column>
      </el-table>
    </template>
  </section>
</template>

<style scoped>
.audit-panel {
  margin-top: 16px;
}
.audit-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-bottom: 8px;
}
.audit-head h4 {
  margin: 0;
  font-size: 14px;
}
.embedded-box {
  margin-bottom: 8px;
}
.block-gap {
  margin: 8px 0;
}
.empty-note {
  padding: 12px;
  color: #909399;
  font-size: 13px;
  background: #f8f8f8;
  border-radius: 4px;
}
.wrap-any {
  word-break: break-all;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}
.small {
  font-size: 12px;
}
.trace {
  color: #909399;
}
</style>
