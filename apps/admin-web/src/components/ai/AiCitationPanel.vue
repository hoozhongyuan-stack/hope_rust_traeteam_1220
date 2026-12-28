<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { getAiCitation, listCitationsByMessage, type AiRow } from '@/lib/apiAi'
import { describeAiError, normalizeCitations, type NormalizedCitation } from '@/lib/aiRules'
import { useSessionStore } from '@/stores/session'
import AiErrorAlert from './AiErrorAlert.vue'

const props = withDefaults(defineProps<{
  messageId?: string | null
  initialCitations?: unknown
  autoLoad?: boolean
}>(), {
  messageId: null,
  initialCitations: () => [],
  autoLoad: false,
})

const session = useSessionStore()
const canQuery061 = computed(() => session.can('api.12.061'))
const canDetail079 = computed(() => session.can('api.12.079'))

const loading = ref(false)
const rows = ref<NormalizedCitation[]>([])
const source = ref<'061' | 'message' | 'empty'>('empty')
const error = ref<unknown | null>(null)
const loadedMessageId = ref<string>('')

const detailVisible = ref(false)
const detailLoading = ref(false)
const detailRow = ref<AiRow | null>(null)
const detailError = ref<unknown | null>(null)

const displayRows = computed(() => rows.value)

async function loadByMessage() {
  error.value = null
  if (!props.messageId) {
    rows.value = normalizeCitations(props.initialCitations)
    source.value = rows.value.length ? 'message' : 'empty'
    return
  }
  if (!canQuery061.value) {
    rows.value = normalizeCitations(props.initialCitations)
    source.value = rows.value.length ? 'message' : 'empty'
    return
  }
  loading.value = true
  try {
    const res = await listCitationsByMessage(props.messageId)
    loadedMessageId.value = props.messageId
    if (res.items.length) {
      rows.value = normalizeCitations(res.items)
      source.value = '061'
    } else {
      const fallback = normalizeCitations(props.initialCitations)
      rows.value = fallback
      source.value = fallback.length ? 'message' : '061'
    }
  } catch (e) {
    error.value = e
    rows.value = normalizeCitations(props.initialCitations)
    source.value = rows.value.length ? 'message' : 'empty'
  } finally {
    loading.value = false
  }
}

watch(
  () => [props.messageId, props.initialCitations] as const,
  () => {
    if (props.autoLoad) void loadByMessage()
    else {
      rows.value = normalizeCitations(props.initialCitations)
      source.value = rows.value.length ? 'message' : 'empty'
    }
  },
  { immediate: true, deep: true },
)

async function openDetail(item: NormalizedCitation) {
  if (!item.id || !item.sourceAvailable || !canDetail079.value) return
  detailVisible.value = true
  detailLoading.value = true
  detailError.value = null
  detailRow.value = null
  try {
    const res = await getAiCitation(item.id)
    detailRow.value = res.row
  } catch (e) {
    detailError.value = e
  } finally {
    detailLoading.value = false
  }
}
</script>

<template>
  <div class="ai-citation-panel" data-test="ai-citation-panel">
    <div class="ai-citation-panel__head">
      <span class="ai-citation-panel__title">引用来源（{{ displayRows.length }}）</span>
      <el-tag size="small" effect="plain" data-test="citation-source-tag">
        {{ source === '061' ? 'API-12-061 实时查询' : source === 'message' ? '消息内联引用' : '按消息展开' }}
      </el-tag>
      <el-button
        v-if="messageId && canQuery061"
        size="small"
        link
        type="primary"
        :loading="loading"
        data-test="citation-load-061"
        @click="loadByMessage"
      >
        {{ source === '061' && loadedMessageId === messageId ? '重新核验' : '查询引用记录（061）' }}
      </el-button>
    </div>
    <p v-if="messageId" class="ai-citation-panel__mid mono">message_id：{{ messageId }}</p>
    <AiErrorAlert v-if="error" :error="error" @retry="loadByMessage" @close="error = null" />
    <div v-if="displayRows.length" class="ai-citation-panel__list" v-loading="loading">
      <div
        v-for="(item, idx) in displayRows"
        :key="item.id || `${messageId || 'm'}-${idx}`"
        class="ai-citation-item"
        :class="{ 'ai-citation-item--invalid': !item.sourceAvailable }"
      >
        <!-- 失效引用：仅显示「引用已失效」占位，绝不显示标题、revision_id 或链接（CT-13） -->
        <template v-if="!item.sourceAvailable">
          <span class="ai-citation-invalid" data-test="citation-invalid">引用已失效</span>
        </template>
        <template v-else>
          <div class="ai-citation-item__top">
            <span class="ai-citation-item__label" data-test="citation-title">{{ item.label }}</span>
            <el-tag size="small" type="success" effect="plain">source_available = true</el-tag>
          </div>
          <p v-if="item.locator" class="ai-citation-item__loc mono" data-test="citation-locator">定位：{{ item.locator }}</p>
          <el-button
            v-if="item.id && canDetail079"
            size="small"
            link
            type="primary"
            @click="openDetail(item)"
          >
            查看引用详情（079）
          </el-button>
        </template>
      </div>
    </div>
    <el-empty v-else :image-size="56" description="该消息无引用记录（降级/纯模型答复或未被授权查看）" data-test="citation-empty" />

    <el-dialog v-model="detailVisible" title="引用记录详情（API-12-079）" width="620px" append-to-body>
      <AiErrorAlert v-if="detailError" :error="detailError" @close="detailError = null" />
      <div v-loading="detailLoading">
        <el-descriptions v-if="detailRow" :column="1" border size="small">
          <el-descriptions-item v-for="(v, k) in detailRow" :key="String(k)" :label="String(k)">
            <span class="mono ai-wrap">{{ typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v ?? '—') }}</span>
          </el-descriptions-item>
        </el-descriptions>
      </div>
    </el-dialog>
  </div>
</template>

<style scoped>
.ai-citation-panel {
  border-top: 1px dashed var(--el-border-color-lighter);
  padding-top: 6px;
  margin-top: 6px;
}
.ai-citation-panel__head {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.ai-citation-panel__title {
  font-weight: 600;
  font-size: 13px;
}
.ai-citation-panel__mid {
  margin: 4px 0;
  font-size: 12px;
  color: var(--el-text-color-secondary);
}
.ai-citation-panel__list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-top: 6px;
}
.ai-citation-item {
  padding: 6px 8px;
  border-radius: 6px;
  background: var(--el-fill-color-lighter);
  border: 1px solid var(--el-border-color-extra-light);
}
.ai-citation-item--invalid {
  background: var(--el-fill-color-light);
  border-style: dashed;
}
.ai-citation-invalid {
  color: var(--el-text-color-secondary);
  font-size: 13px;
  user-select: none;
}
.ai-citation-item__top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.ai-citation-item__label {
  font-weight: 600;
  font-size: 13px;
}
.ai-citation-item__loc {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--el-text-color-regular);
  word-break: break-all;
}
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
.ai-wrap {
  word-break: break-all;
}
</style>
