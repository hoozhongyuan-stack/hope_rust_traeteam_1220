<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { loadContractFacts, type ContractFactBundle } from '@/lib/apiProject'
import { contractFactRows, FINANCE_FACTS_NOTE, paymentTermRows, pmText } from '@/lib/projectLogic'

const props = withDefaults(
  defineProps<{
    contractId: string
    title?: string
  }>(),
  { title: '收款节点与触发/调整事实（CT-06，只写事实，不建应收）' },
)

const bundle = ref<ContractFactBundle>({ contract: null, version: null, paymentTerms: [], facts: [], errors: [] })
const loading = ref(false)
const loaded = ref(false)

const termRows = computed(() => paymentTermRows(bundle.value.version))
const factRows = computed(() => contractFactRows(bundle.value.facts))

async function load(): Promise<void> {
  if (!props.contractId) {
    bundle.value = { contract: null, version: null, paymentTerms: [], facts: [], errors: ['项目未关联主合同'] }
    loaded.value = true
    return
  }
  loading.value = true
  try {
    bundle.value = await loadContractFacts(props.contractId)
    loaded.value = true
  } finally {
    loading.value = false
  }
}

watch(
  () => props.contractId,
  () => {
    void load()
  },
  { immediate: true },
)

defineExpose({ reload: load })
</script>

<template>
  <el-card v-loading="loading" shadow="never" style="margin-bottom: 12px" data-test="p4-facts-card">
    <template #header>
      <div class="actions-row" style="justify-content: space-between">
        <strong>{{ title }}</strong>
        <el-button size="small" text data-test="p4-facts-reload" @click="load">刷新事实</el-button>
      </div>
    </template>

    <el-alert type="info" :closable="false" show-icon :title="FINANCE_FACTS_NOTE" style="margin-bottom: 10px" data-test="p4-facts-note" />

    <div v-if="bundle.errors.length" class="p4-facts-errors" data-test="p4-facts-error">
      <el-alert
        v-for="(e, idx) in bundle.errors"
        :key="idx"
        type="warning"
        :closable="false"
        show-icon
        :title="e"
        style="margin-bottom: 6px"
      />
    </div>

    <div v-if="bundle.contract" class="p4-facts-contract" data-test="p4-facts-contract">
      <span class="muted">主合同：</span>
      <strong>{{ pmText(bundle.contract.contract_no) }} · {{ pmText(bundle.contract.title) }}</strong>
      <span v-if="bundle.version" class="muted" style="margin-left: 10px">
        生效版本：第 {{ pmText(bundle.version.revision) }} 版（{{ pmText(bundle.version.state) }}）
      </span>
    </div>

    <div v-if="termRows.length" style="margin-top: 8px">
      <div class="muted" style="font-size: 12px; margin-bottom: 4px">合同约定收款节点（仅展示约定，不代表应收/到账）</div>
      <el-table :data="termRows" size="small" border data-test="p4-facts-terms">
        <el-table-column prop="installment" label="期次" width="70" />
        <el-table-column prop="amount" label="约定金额" min-width="120" />
        <el-table-column prop="trigger" label="触发条件" min-width="110" />
        <el-table-column prop="termDays" label="账期(天)" width="90" />
      </el-table>
    </div>

    <div v-if="factRows.length" style="margin-top: 10px">
      <div class="muted" style="font-size: 12px; margin-bottom: 4px">
        节点触发/调整事实（来源合同模块 ct_event，调整不删除原触发事实；财务应收与开票归属 B4）
      </div>
      <el-table :data="factRows" size="small" border data-test="p4-facts-table">
        <el-table-column prop="kindLabel" label="事实类型" min-width="220" />
        <el-table-column prop="installment" label="期次" width="70" />
        <el-table-column prop="amount" label="金额" min-width="110" />
        <el-table-column prop="trigger" label="触发/来源" min-width="100" />
        <el-table-column prop="source" label="来源节点" min-width="100" />
        <el-table-column prop="node" label="项目节点" min-width="160" show-overflow-tooltip />
        <el-table-column prop="fromState" label="原状态" width="90" />
        <el-table-column prop="toState" label="新状态" width="110" />
        <el-table-column prop="eventKey" label="事件键" min-width="200" show-overflow-tooltip />
        <el-table-column prop="occurredAt" label="发生时间" min-width="170" />
      </el-table>
    </div>

    <div v-else-if="loaded && !bundle.errors.length" class="muted" style="margin-top: 8px" data-test="p4-facts-empty">
      暂无收款节点触发或调整事实（尚未达成上线/验收/匹配关键字里程碑，或合同未约定对应节点）。
    </div>
  </el-card>
</template>
