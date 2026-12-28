<script setup lang="ts">
import { kbStateLabel } from '@/lib/knowledgeRules'
import KbErrorAlert from './KbErrorAlert.vue'

const props = withDefaults(defineProps<{
  attachments: Array<Record<string, unknown>>
  mode?: 'public' | 'portal' | 'staff'
  downloadingFileId?: string | null
  downloadError?: unknown
  retryAfterSecs?: number
}>(), {
  mode: 'staff',
  downloadingFileId: null,
  retryAfterSecs: undefined,
})

defineEmits<{
  download: [fileId: string]
}>()

function fileIdOf(a: Record<string, unknown>): string {
  return String(a.file_id || a.attachment_id || '')
}

function sizeLabel(v: unknown): string {
  const n = Number(v)
  if (!Number.isFinite(n) || n < 0) return '—'
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`
  return `${(n / (1024 * 1024)).toFixed(1)} MB`
}
</script>

<template>
  <section class="kb-attachment-list" data-test="kb-attachment-list">
    <div class="kb-blk-note" data-test="kb-blk-note" style="font-size: 12px; color: var(--el-text-color-secondary); margin-bottom: 8px; line-height: 1.6">
      <template v-if="mode === 'public'">
        公开附件下载走受控 070 端点（仅要求附件已核实 ready、downloadable=true 且所属发布未下架）；下方如实展示服务端返回的 binding_id 与 downloadable。
      </template>
      <template v-else>
        附件基座 B5-BLK-02 未批准：上传、绑定、版本替换未开放，员工端/客户中心受控下载链路（binding_id）未下发。列表如实展示 binding_id 与 downloadable，下载按钮保持禁用，绝不伪造可用下载链接。
      </template>
    </div>
    <el-alert
      v-if="mode !== 'public' && attachments.length"
      type="info"
      :closable="false"
      show-icon
      data-test="kb-blk-download-banner"
      title="B5-BLK-02 阻断：员工端/客户中心受控附件下载接口未开放"
      description="下载按钮已禁用（不可点击）。binding_id 为 null 时客户端绝不编造 UUID；downloadable 字段为服务端原始返回，按原值展示。"
      style="margin-bottom: 8px"
    />

    <div v-if="!attachments.length" data-test="kb-attachment-empty" style="font-size: 13px; color: var(--el-text-color-secondary); padding: 6px 0">
      本版本暂无可展示的已核实附件
    </div>

    <div
      v-for="(a, idx) in attachments"
      :key="String(a.attachment_id || idx)"
      class="kb-attachment-row"
      data-test="kb-attachment-item"
      style="border: 1px solid var(--el-border-color-light); border-radius: 6px; padding: 10px 12px; margin-bottom: 8px"
    >
      <div style="display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap">
        <div style="font-weight: 600">{{ String(a.title || a.name || '未命名附件') }}</div>
        <span style="font-size: 12px" data-test="kb-attachment-parse-state">{{ a.parse_state ? kbStateLabel(a.parse_state) : '' }}</span>
      </div>
      <div style="font-size: 12px; color: var(--el-text-color-regular); margin-top: 4px; font-family: monospace; word-break: break-all">
        <div>attachment_id：{{ String(a.attachment_id || '—') }}</div>
        <div>file_id：{{ String(a.file_id || '—') }}</div>
        <div data-test="kb-attachment-binding-id">binding_id：{{ a.binding_id === null || a.binding_id === undefined ? 'null' : String(a.binding_id) }}（<template v-if="a.binding_id === null || a.binding_id === undefined">服务端未下发绑定标识</template><template v-else>已下发</template>）</div>
        <div data-test="kb-attachment-downloadable">downloadable：{{ String(Boolean(a.downloadable)) }} · 大小：{{ sizeLabel(a.byte_size) }} · 类型：{{ String(a.media_type || '—') }}</div>
      </div>
      <div style="margin-top: 8px; display: flex; gap: 8px; align-items: center; flex-wrap: wrap">
        <el-button
          v-if="mode === 'public'"
          size="small"
          type="primary"
          :disabled="a.downloadable !== true || Boolean(downloadingFileId) || (retryAfterSecs !== undefined && retryAfterSecs > 0)"
          :loading="Boolean(downloadingFileId) && downloadingFileId === fileIdOf(a)"
          data-test="kb-attachment-download"
          @click="$emit('download', fileIdOf(a))"
        >
          {{ retryAfterSecs !== undefined && retryAfterSecs > 0 ? `限流冷却 ${retryAfterSecs}s` : '下载附件（070）' }}
        </el-button>
        <el-button
          v-else
          size="small"
          disabled
          data-test="kb-attachment-download-disabled"
          title="B5-BLK-02 未批准：binding_id 为空或受控下载基座未开放"
        >
          下载（B5-BLK-02 阻断）
        </el-button>
      </div>
    </div>

    <KbErrorAlert
      v-if="downloadError"
      :error="downloadError"
      :show-close="false"
      data-test="kb-attachment-error"
    />
  </section>
</template>
