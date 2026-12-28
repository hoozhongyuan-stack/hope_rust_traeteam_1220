<script setup lang="ts">
import { computed } from 'vue'

const props = withDefaults(defineProps<{
  text?: string | null
  query?: string
}>(), {
  text: '',
  query: '',
})

const segments = computed(() => {
  const raw = String(props.text ?? '')
  const q = (props.query || '').trim()
  if (!q || !raw) return [{ text: raw, mark: false }]
  const lowerRaw = raw.toLowerCase()
  const lowerQ = q.toLowerCase()
  const out: Array<{ text: string; mark: boolean }> = []
  let pos = 0
  while (pos < raw.length) {
    const idx = lowerRaw.indexOf(lowerQ, pos)
    if (idx < 0) {
      out.push({ text: raw.slice(pos), mark: false })
      break
    }
    if (idx > pos) out.push({ text: raw.slice(pos, idx), mark: false })
    out.push({ text: raw.slice(idx, idx + q.length), mark: true })
    pos = idx + q.length
  }
  return out.length ? out : [{ text: raw, mark: false }]
})
</script>

<template>
  <p class="kb-snippet" data-test="kb-snippet" style="margin: 6px 0; line-height: 1.65; word-break: break-word"><template v-for="(seg, i) in segments" :key="i"><mark v-if="seg.mark" style="background: #fff1a8; color: inherit; padding: 0 2px">{{ seg.text }}</mark><span v-else>{{ seg.text }}</span></template></p>
</template>
