<script setup lang="ts">
import { ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessage } from 'element-plus'
import { sessionApi } from '@/lib/api'
import type { SessionDevice } from '@/types/api'
import { formatDateTime } from '@/lib/time'
import ErrorBanner from './ErrorBanner.vue'
import ReasonDialog from './ReasonDialog.vue'
import StatusPill from './StatusPill.vue'
import { useSessionStore } from '@/stores/session'

const props = defineProps<{ modelValue: boolean }>()
const emit = defineEmits<{ 'update:modelValue': [boolean] }>()

const router = useRouter()
const session = useSessionStore()
const items = ref<SessionDevice[]>([])
const loading = ref(false)
const error = ref<unknown>(null)

const revokeTarget = ref<SessionDevice | null>(null)
const revokeVisible = ref(false)

async function load() {
  loading.value = true
  error.value = null
  try {
    items.value = await sessionApi.list()
  } catch (err) {
    error.value = err
  } finally {
    loading.value = false
  }
}

watch(
  () => props.modelValue,
  (open) => {
    if (open) void load()
  },
)

function openRevoke(row: SessionDevice) {
  revokeTarget.value = row
  revokeVisible.value = true
}

async function doRevoke(payload: { reason: string }) {
  if (!revokeTarget.value) return
  const target = revokeTarget.value
  await sessionApi.revoke(target.id, target.row_version, payload.reason)
  await load()
  if (target.current || target.id === session.me?.session_id) {
    session.clearLocalSession()
    void router.push('/login')
  } else {
    ElMessage.success('目标设备会话已强制退出')
  }
}
</script>

<template>
  <el-drawer
    :model-value="modelValue"
    title="我的在线设备会话（G06 / API-09-086）"
    size="640px"
    @update:model-value="(v: boolean) => emit('update:modelValue', v)"
  >
    <ErrorBanner :error="error" @close="error = null" />
    <div v-if="!session.csrfReady" class="muted" style="margin-bottom: 12px">
      提示：当前缺少内存防伪令牌，强退操作前需先完成重新验证。<a href="javascript:void(0)" @click="session.openReauth('强退设备前需刷新防伪令牌')">立即验证</a>
    </div>
    <div class="actions-row" style="margin-bottom: 12px">
      <el-button size="small" :loading="loading" @click="load">刷新设备列表</el-button>
    </div>
    <el-table :data="items" v-loading="loading" row-key="id">
      <el-table-column prop="device" label="设备标识" min-width="180" show-overflow-tooltip />
      <el-table-column label="最近活动（北京时间）" width="165">
        <template #default="{ row }">{{ formatDateTime(row.last_seen_at) }}</template>
      </el-table-column>
      <el-table-column label="状态" width="100">
        <template #default="{ row }">
          <StatusPill :value="row.current ? 'active' : 'scheduled'" :label="row.current ? '当前设备' : '有效会话'" />
        </template>
      </el-table-column>
      <el-table-column label="操作" width="110" fixed="right">
        <template #default="{ row }">
          <el-button size="small" type="danger" plain @click="openRevoke(row)">强制退出</el-button>
        </template>
      </el-table-column>
    </el-table>
    <el-empty v-if="!loading && !error && items.length === 0" description="暂无有效设备会话" :image-size="60" />

    <ReasonDialog
      v-model="revokeVisible"
      title="注销指定设备会话"
      action-label="确认强制退出"
      :target-summary="revokeTarget ? `${revokeTarget.device || '未标识设备'}（${revokeTarget.id.slice(0, 8)}…）` : ''"
      impact-text="强退后该设备会话立即失效且不可恢复；若强退当前设备，本页面也会退出到登录页。"
      danger
      :submit="({ reason }) => doRevoke({ reason })"
    />
  </el-drawer>
</template>
