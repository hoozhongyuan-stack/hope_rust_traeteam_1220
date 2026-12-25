<script setup lang="ts">
import { computed } from 'vue'
import { useTicketContext, type ActiveConflict } from '@/composables/ticketContext'

const props = defineProps<{ conflict?: ActiveConflict | null }>()
const ctx = useTicketContext()
const active = computed(() => props.conflict !== undefined ? props.conflict : ctx.conflict.value)

async function onRetry() {
  const fn = active.value?.retry
  if (fn) await fn()
}
</script>

<template>
  <div
    v-if="active"
    class="ticket-conflict-card"
    :data-test="active.kind === 'conflict-412' ? 'ticket-conflict-412' : 'ticket-refresh-428'"
  >
    <el-alert
      :type="active.kind === 'conflict-412' ? 'warning' : 'info'"
      :closable="false"
      show-icon
    >
      <template #title>
        <strong>{{ active.kind === 'conflict-412' ? '412 版本冲突双栏对照' : '428 刷新重取最新版本' }} · {{ active.title }}</strong>
      </template>
      <div class="conflict-note" data-test="ticket-conflict-note">{{ active.note }}</div>
      <div class="conflict-versions">
        <span>本地基准版本：<b data-test="ticket-local-version">{{ active.localVersion ?? '缺失' }}</b></span>
        <span>服务端最新版本：<b data-test="ticket-latest-version">{{ active.latestVersion ?? '—' }}</b></span>
      </div>
      <el-table :data="active.rows" size="small" border style="margin-top: 8px" data-test="ticket-conflict-table">
        <el-table-column prop="label" label="字段" min-width="140" />
        <el-table-column prop="mine" label="本地基准/本次提交" min-width="180">
          <template #default="{ row }">
            <span :class="{ 'diff-text': row.differs }">{{ row.mine }}</span>
          </template>
        </el-table-column>
        <el-table-column prop="server" label="服务端最新值" min-width="180">
          <template #default="{ row }">
            <span :class="{ 'diff-text': row.differs }">{{ row.server }}</span>
          </template>
        </el-table-column>
      </el-table>
      <div v-if="active.hasMasked" class="masked-note">
        含服务端掩码字段：掩码值仅用于对照展示，重提时不会用掩码串覆盖原值。
      </div>
      <div style="margin-top: 10px; display: flex; gap: 10px; flex-wrap: wrap">
        <el-button
          v-if="active.retry"
          type="primary"
          size="small"
          :loading="ctx.busy.value"
          data-test="ticket-conflict-retry"
          @click="onRetry"
        >
          已核对对照，按最新版本 v{{ active.latestVersion }} 重新提交
        </el-button>
        <el-button size="small" data-test="ticket-conflict-dismiss" @click="ctx.conflict.value = null">暂不提交，保留本地输入</el-button>
      </div>
    </el-alert>
  </div>
</template>

<style scoped>
.ticket-conflict-card {
  margin: 10px 0;
}
.conflict-note {
  margin-top: 4px;
  font-size: 13px;
  line-height: 1.6;
}
.conflict-versions {
  display: flex;
  gap: 20px;
  margin-top: 6px;
  font-size: 13px;
}
.diff-text {
  color: #c45656;
  font-weight: 600;
}
.masked-note {
  margin-top: 6px;
  font-size: 12px;
  color: #8c6d1f;
}
</style>
