<script setup lang="ts">
import { computed } from 'vue'
import { CONTRACT_GAPS, gapsForUi, type ContractGapItem } from '@/lib/b2Catalog'

const props = defineProps<{
  uiCode?: string
  codes?: string[]
  maxVisible?: number
}>()

const items = computed<ContractGapItem[]>(() => {
  if (props.codes && props.codes.length) {
    return CONTRACT_GAPS.filter((g) => props.codes!.includes(g.code))
  }
  if (!props.uiCode) return []
  const matched = gapsForUi(props.uiCode).filter((g) => g.level !== '文档差异' || g.code === 'B2-FE-G06')
  return matched.slice(0, props.maxVisible || 6)
})

function tagType(level: string): 'danger' | 'warning' | 'info' | 'primary' {
  if (level === '部分阻断') return 'danger'
  if (level === '契约缺口') return 'warning'
  if (level === '顺延项') return 'info'
  return 'primary'
}
</script>

<template>
  <el-card v-if="items.length" shadow="never" class="gap-card" data-test="contract-gap-card">
    <el-collapse>
      <el-collapse-item name="gaps">
        <template #title>
          <div class="actions-row">
            <el-tag size="small" type="info" effect="plain">顺延 / 差异 / 未开放子项说明</el-tag>
            <span style="font-size: 13px">
              本页已挂载接口均已放开并走真实鉴权写入；剩余 {{ items.length }} 项顺延批次、未开放子项或文档差异如实说明（不伪造成功）· 点击查看明细
            </span>
          </div>
        </template>
        <div v-for="g in items" :key="g.code" class="gap-item">
          <div class="actions-row" style="margin-bottom: 4px">
            <span class="mono" style="font-weight: 600">{{ g.code }}</span>
            <el-tag size="small" :type="tagType(g.level)">{{ g.level }}</el-tag>
            <strong style="font-size: 13px">{{ g.title }}</strong>
          </div>
          <div style="font-size: 12px; line-height: 19px"><span class="muted">处理口径：</span>{{ g.handling }}</div>
          <div class="muted" style="font-size: 12px; line-height: 18px; margin-top: 2px">
            代码核对依据：{{ g.evidence }}（出处：{{ g.formalRef }}）
          </div>
        </div>
      </el-collapse-item>
    </el-collapse>
  </el-card>
</template>

<style scoped>
.gap-card {
  border-color: #e6d8b8;
  background: #fffdf8;
}
.gap-item {
  padding: 8px 0;
  border-top: 1px dashed var(--color-border);
}
.gap-item:first-child {
  border-top: 0;
}
</style>
