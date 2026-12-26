<script setup lang="ts">
/**
 * 412 STALE_VERSION 双栏对照卡（PRODUCT §11.2.3 / CT-10）：
 * 左栏为本地起草时快照/本次拟提交值，右栏为重新拉取的服务端最新值；绝不自动覆盖或静默重提。
 */
defineProps<{
  visible: boolean
  localRows: Array<{ label: string; value: string }>
  serverRows: Array<{ label: string; value: string }>
  loading?: boolean
  error?: unknown | null
}>()

const emit = defineEmits<{
  reload: []
  keepLocal: []
}>()
</script>

<template>
  <el-card v-if="visible" shadow="never" class="conflict-card" data-testid="if-match-conflict-card">
    <template #header>
      <div class="head">
        <el-tag type="warning" size="small">If-Match 412 版本冲突对照</el-tag>
        <span class="title">本地编辑基线与当前服务端最新数据对照（未经确认不会覆盖提交）</span>
      </div>
    </template>
    <el-row :gutter="12">
      <el-col :xs="24" :sm="12">
        <h4>本地快照 / 本次填写</h4>
        <dl class="kv">
          <template v-for="(r, i) in localRows" :key="`l-${i}`">
            <dt>{{ r.label }}</dt>
            <dd class="mono">{{ r.value || '—' }}</dd>
          </template>
        </dl>
      </el-col>
      <el-col :xs="24" :sm="12">
        <h4>服务端最新（已重新读取）</h4>
        <dl class="kv server">
          <template v-for="(r, i) in serverRows" :key="`s-${i}`">
            <dt>{{ r.label }}</dt>
            <dd class="mono">{{ r.value || '—' }}</dd>
          </template>
        </dl>
        <p v-if="loading" class="muted">正在拉取最新版本…</p>
      </el-col>
    </el-row>
    <div class="footer">
      <span class="muted">刷新基线不会修改已落库数据；采用本地填写重提仍需您显式再次确认。</span>
      <el-space>
        <el-button size="small" data-testid="conflict-reload" @click="emit('reload')">放弃本次修改并采用最新版本</el-button>
        <el-button size="small" type="warning" plain data-testid="conflict-keep-local" @click="emit('keepLocal')">保留当前填写并以最新版本为基线</el-button>
      </el-space>
    </div>
  </el-card>
</template>

<style scoped>
.conflict-card {
  margin: 10px 0;
  border-color: var(--el-color-warning-light-5);
}
.head {
  display: flex;
  gap: 8px;
  align-items: center;
  flex-wrap: wrap;
}
.title {
  font-weight: 600;
  font-size: 13px;
}
h4 {
  margin: 4px 0 8px;
  font-size: 13px;
}
.kv {
  display: grid;
  grid-template-columns: 110px 1fr;
  gap: 4px 8px;
  margin: 0;
  font-size: 12px;
}
.kv dt {
  color: var(--el-text-color-secondary);
}
.kv dd {
  margin: 0;
  word-break: break-all;
}
.kv.server {
  background: var(--el-fill-color-light);
  padding: 8px;
  border-radius: 4px;
}
.footer {
  margin-top: 10px;
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}
.muted {
  color: var(--el-text-color-secondary);
  font-size: 12px;
}
.mono {
  font-family: var(--hope-font-mono, monospace);
}
</style>
