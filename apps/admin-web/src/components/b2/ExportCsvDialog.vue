<script setup lang="ts">
import { reactive, ref, watch } from 'vue'
import { useB2Context } from '@/composables/b2Context'
import { fetchControlledFile, requestExportCsv } from '@/lib/apiB2'
import { str, type Row } from '@/lib/b2Types'
import ErrorBanner from '@/components/ErrorBanner.vue'
import ActionButton from './ActionButton.vue'

const EXPORT_PRESETS: Record<string, string[]> = {
  'crm-lead': ['code', 'title', 'company', 'mobile', 'email', 'status', 'assignment', 'first_source', 'created_at'],
  'crm-customer': ['code', 'name', 'kind', 'lifecycle', 'ownership', 'risk', 'credit_code', 'created_at'],
  'crm-opportunity': ['code', 'name', 'kind', 'expected', 'state', 'stage_id', 'created_at'],
  'crm-quote': ['code', 'revision', 'total', 'tax', 'status', 'valid_until', 'current_flag', 'created_at'],
}

const visible = defineModel<boolean>({ default: false })
const props = defineProps<{ objectType: string; objectLabel: string }>()

const ctx = useB2Context()
const fields = ref<string[]>([...EXPORT_PRESETS['crm-lead']])
const error = ref<unknown>(null)
const submitting = ref(false)
const result = ref<Row | null>(null)
const downloading = ref(false)
const feedback = reactive({ text: '' })

watch(
  () => [visible.value, props.objectType],
  () => {
    if (visible.value) {
      fields.value = [...(EXPORT_PRESETS[props.objectType] || EXPORT_PRESETS['crm-lead'])]
      result.value = null
      error.value = null
      feedback.text = ''
    }
  },
)

async function onSubmit() {
  if (submitting.value || !fields.value.length) return
  error.value = null
  submitting.value = true
  try {
    const data = await ctx.runAction('file.export', () => requestExportCsv(props.objectType, fields.value), {
      silent: true,
    })
    if (!data) {
      if (!ctx.canDo('file.export')) error.value = new Error('无受控导出权限（me.permissions 不含 API-15-013 或已被服务端 403 锁定），未发送导出请求。')
      return
    }
    result.value = data
  } catch (err) {
    error.value = err
  } finally {
    submitting.value = false
  }
}

async function downloadNow(fileId: string) {
  if (!fileId || downloading.value || !ctx.canDo('file.download')) return
  downloading.value = true
  try {
    const { blob, filename } = await fetchControlledFile(fileId)
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = filename
    document.body.appendChild(a)
    a.click()
    a.remove()
    setTimeout(() => URL.revokeObjectURL(url), 1000)
    feedback.text = `已通过受控接口重新鉴权下载文件：${filename}`
  } catch (err) {
    error.value = err
  } finally {
    downloading.value = false
  }
}
</script>

<template>
  <el-dialog v-model="visible" :title="`受控 CSV 导出 · ${objectLabel}`" width="560px" style="max-width: calc(100vw - 32px)" data-test="export-csv-dialog">
    <ErrorBanner :error="error" @close="error = null" />
    <el-alert
      type="info"
      :closable="false"
      show-icon
      title="P0-3 A 最小受控导出（API-15-013 / 009）"
      description="服务端按当前账号数据范围与字段权限（masked/hidden）裁剪生成 CSV 并落受控文件；不含成本/底价/提成等禁导出字段，下载时再次逐对象鉴权并写审计。非 PDF/Excel 导出（顺延）。"
      style="margin-bottom: 14px"
    />
    <el-form label-position="top" @submit.prevent="onSubmit">
      <el-form-item label="导出字段（按当前行可见字段）">
        <el-checkbox-group v-model="fields">
          <el-checkbox v-for="f in EXPORT_PRESETS[props.objectType]" :key="f" :value="f">{{ f }}</el-checkbox>
        </el-checkbox-group>
      </el-form-item>
    </el-form>

    <div v-if="result" class="panel" style="padding: 12px; background: #f6fbf6">
      <div>导出已生成（202 已受理）：<code>{{ str(result, 'file_id') || str(result, 'id') }}</code></div>
      <div v-if="feedback.text" class="muted" style="margin-top: 4px">{{ feedback.text }}</div>
      <div class="actions-row" style="margin-top: 8px">
        <ActionButton
          rule-id="file.download"
          label="立即受控下载 CSV"
          :loading="downloading"
          :disabled-reason="ctx.canDo('file.download') ? '' : '缺少文件受控读取权限（API-15-009）'"
          @click="downloadNow(str(result, 'file_id') || str(result, 'id'))"
        />
      </div>
    </div>

    <div class="actions-row" style="margin-top: 10px; gap: 8px">
      <el-tooltip content="PDF 导出依赖服务端文档渲染与导出队列，顺延 B6（TECH §14.5），按钮禁用且不发请求" placement="top">
        <span><el-button size="small" disabled data-test="export-pdf-btn">导出 PDF（顺延 B6）</el-button></span>
      </el-tooltip>
      <el-tooltip content="Excel 导出依赖服务端文档渲染与导出队列，顺延 B6（TECH §14.5），按钮禁用且不发请求" placement="top">
        <span><el-button size="small" disabled data-test="export-excel-btn">导出 Excel（顺延 B6）</el-button></span>
      </el-tooltip>
    </div>

    <template #footer>
      <el-button :disabled="submitting" @click="visible = false">关闭</el-button>
      <ActionButton
        rule-id="file.export"
        :label="submitting ? '生成中…' : '生成受控导出'"
        :loading="submitting"
        :disabled-reason="!fields.length ? '至少选择一个导出字段' : ''"
        @click="onSubmit"
      />
    </template>
  </el-dialog>
</template>
