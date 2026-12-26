<script setup lang="ts">
import { computed, ref } from 'vue'
import { ElMessage } from 'element-plus'
import { downloadFinanceFile, saveBlobDownload, uploadFinanceFile, validateUploadFile } from '@/lib/apiFinance'
import { isUuid } from '@/lib/financeRules'
import FinErrorAlert from './FinErrorAlert.vue'

const props = withDefaults(
  defineProps<{
    modelValue: string
    label?: string
    required?: boolean
    purpose?: string
    error?: string
    accept?: string
  }>(),
  { label: '凭据文件（proof_id）', required: false, purpose: 'fin_s1_proof', accept: '.csv,.txt,.pdf,.png,.jpg,.jpeg,.json' },
)

const emit = defineEmits<{
  'update:modelValue': [value: string]
  uploaded: [fileId: string, fileName: string]
}>()

const uploading = ref(false)
const lastFileName = ref('')
const errObj = ref<unknown | null>(null)
const localError = computed(() => (errObj.value ? (errObj.value as Error).message || '文件操作失败' : ''))
const displayError = computed(() => localError.value || props.error || undefined)
const downloading = ref(false)

async function onFileChange(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  const problem = validateUploadFile(file)
  if (problem) {
    errObj.value = new Error(problem)
    return
  }
  errObj.value = null
  uploading.value = true
  try {
    const res = await uploadFinanceFile(file, props.purpose)
    lastFileName.value = file.name
    emit('update:modelValue', res.fileId)
    emit('uploaded', res.fileId, file.name)
    ElMessage.success(`凭据已上传并通过完整性校验：${file.name}`)
  } catch (err) {
    errObj.value = err
  } finally {
    uploading.value = false
  }
}

async function download() {
  if (!isUuid(props.modelValue)) return
  downloading.value = true
  errObj.value = null
  try {
    const { blob, filename } = await downloadFinanceFile(props.modelValue)
    saveBlobDownload(blob, filename)
    ElMessage.success('凭据已通过服务端受控下载（非外部直链）')
  } catch (err) {
    errObj.value = err
  } finally {
    downloading.value = false
  }
}
</script>

<template>
  <el-form-item :label="label" :required="required" :error="displayError" data-testid="fin-file-field">
    <div class="file-box">
      <el-input :model-value="modelValue" placeholder="文件 UUID（可上传自动填入或手工填入）" class="mono-input" @update:model-value="(v: string) => emit('update:modelValue', v)" />
      <el-space wrap>
        <label class="upload-btn">
          <el-button size="small" type="primary" plain :loading="uploading">上传文件</el-button>
          <input type="file" :accept="accept" class="native-file" @change="onFileChange" />
        </label>
        <el-button v-if="modelValue" size="small" :loading="downloading" data-testid="file-download-btn" @click="download">受控下载</el-button>
        <el-button v-if="modelValue" size="small" link @click="emit('update:modelValue', '')">清除</el-button>
      </el-space>
    </div>
    <div class="tip">文件经员工上传通道校验就绪（ready）后使用；下载仅经服务端鉴权流（不回显外部对象存储直链）。</div>
    <div v-if="lastFileName" class="fname">本次上传：{{ lastFileName }}</div>
    <FinErrorAlert :error="errObj" @clear="errObj = null" />
  </el-form-item>
</template>

<style scoped>
.file-box {
  width: 100%;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.upload-btn {
  display: inline-flex;
  cursor: pointer;
}
.native-file {
  display: none;
}
.tip {
  font-size: 12px;
  color: var(--el-text-color-secondary);
  margin-top: 4px;
  line-height: 1.4;
}
.fname {
  font-size: 12px;
  color: var(--el-color-success);
  margin-top: 2px;
}
.mono-input :deep(input) {
  font-family: var(--hope-font-mono, monospace);
}
</style>
