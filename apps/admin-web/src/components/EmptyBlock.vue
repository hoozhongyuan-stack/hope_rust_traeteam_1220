<script setup lang="ts">
defineProps<{
  filterEmpty?: boolean
  description?: string
  canCreate?: boolean
  createLabel?: string
}>()

defineEmits<{ clear: []; create: [] }>()
</script>

<template>
  <el-empty :description="filterEmpty ? '没有符合当前筛选条件的数据' : description || '暂无数据'" :image-size="72">
    <div class="actions-row" style="justify-content: center">
      <el-button v-if="filterEmpty" @click="$emit('clear')">清空筛选条件</el-button>
      <el-button v-if="canCreate" type="primary" plain @click="$emit('create')">
        {{ createLabel || '新建' }}
      </el-button>
    </div>
  </el-empty>
</template>
