<script setup lang="ts">
import { useTicketContext } from '@/composables/ticketContext'
import TicketConflictCard from './TicketConflictCard.vue'

const ctx = useTicketContext()
</script>

<template>
  <div class="ticket-feedback" data-test="ticket-feedback">
    <el-alert
      v-if="ctx.lastError.value"
      type="error"
      :closable="false"
      show-icon
      style="margin-bottom: 10px"
      :class="{ 'insufficient-rights-alert': ctx.lastError.value.kind === 'insufficient-rights' }"
      data-test="ticket-error"
      :data-error-code="ctx.lastError.value.code"
      :data-error-kind="ctx.lastError.value.kind || ''"
    >
      <template #title>
        <strong>{{ ctx.lastError.value.title }}</strong>
      </template>
      <div style="line-height: 1.6" data-test="ticket-error-detail">{{ ctx.lastError.value.detail }}</div>
    </el-alert>
    <TicketConflictCard />
  </div>
</template>
