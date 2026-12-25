<script setup lang="ts">
import { computed } from 'vue'
import type { VersionConflictInfo } from '@/composables/b2Context'

const props = defineProps<{
  info: VersionConflictInfo | null
}>()

const emit = defineEmits<{ close: [] }>()

const isRefresh = computed(() => props.info?.kind === 'refresh-428')
</script>

<template>
  <el-card v-if="info" class="conflict-card" shadow="never" :data-test="isRefresh ? 'version-refresh-card' : 'version-conflict-card'">
    <template #header>
      <div class="actions-row" style="justify-content: space-between">
        <strong>{{ isRefresh ? '版本号缺失（428 VERSION_REQUIRED）：请刷新重取原单' : '版本冲突（412）：服务端最新值与我的修改对照' }}</strong>
        <el-button size="small" text @click="emit('close')">收起提示</el-button>
      </div>
    </template>
    <el-alert :type="isRefresh ? 'info' : 'warning'" :closable="false" show-icon :title="info.summary" style="margin-bottom: 12px" />
    <p class="muted" style="font-size: 13px">
      {{
        isRefresh
          ? '本次动作未携带有效 If-Match 版本号，服务端未执行任何变更。点击下方「刷新重取最新版本并重试」将实时拉取最新对象版本后再发送本次动作。'
          : '系统不会自动用新 If-Match 盲覆盖重发。请核对下表；确认后才会使用服务端最新版本号重新提交你的修改。'
      }}
    </p>
    <el-table :data="info.rows" size="small" border max-height="320">
      <el-table-column prop="label" label="字段" min-width="120" />
      <el-table-column prop="mine" label="本次基准值" min-width="180" show-overflow-tooltip />
      <el-table-column prop="server" label="服务端最新值" min-width="180" show-overflow-tooltip />
      <el-table-column label="差异" width="90">
        <template #default="scope">
          <el-tag size="small" :type="scope?.row?.differs ? 'warning' : 'info'">{{ scope?.row?.differs ? '不一致' : '一致' }}</el-tag>
        </template>
      </el-table-column>
    </el-table>
    <div v-if="!isRefresh && info.hasMasked" class="text-danger" style="margin-top: 8px; font-size: 13px">
      对照中存在按字段权限掩码或隐藏的字段，为防止把掩码值覆盖真实数据，已禁止一键重提；请刷新原单后再编辑非掩码字段。
    </div>
    <div class="actions-row" style="margin-top: 12px; justify-content: flex-end">
      <el-button size="small" @click="emit('close')">{{ isRefresh ? '取消本次操作' : '取消本次提交' }}</el-button>
      <el-button
        v-if="isRefresh"
        size="small"
        type="primary"
        data-test="version-refresh-retry"
        @click="info.retryWithVersion(info.latestVersion)"
      >
        刷新重取最新版本并重试
      </el-button>
      <el-button
        v-else
        size="small"
        type="primary"
        :disabled="info.hasMasked"
        data-test="conflict-confirm-retry"
        @click="info.retryWithVersion(info.latestVersion)"
      >
        确认按服务端最新版本重新提交
      </el-button>
    </div>
  </el-card>
</template>
