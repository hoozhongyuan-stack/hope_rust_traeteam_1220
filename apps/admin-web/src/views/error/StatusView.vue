<script setup lang="ts">
import { computed } from 'vue'
import { useRouter } from 'vue-router'
import { useSessionStore } from '@/stores/session'

const props = defineProps<{ kind: '403' | '404' }>()
const router = useRouter()
const session = useSessionStore()

const title = computed(() => (props.kind === '403' ? '当前账号无权访问该页面' : '页面不存在或地址有误'))
const desc = computed(() =>
  props.kind === '403'
    ? '菜单与操作入口已按当前权限点裁剪；若需访问请联系组织管理员核验角色绑定、授权规则和数据范围。'
    : '目标页面不存在或链接已失效，请从左侧导航重新进入。',
)

function goHome() {
  void router.push('/portal/contexts')
}

async function goLogin() {
  await session.logout()
  void router.push('/login')
}
</script>

<template>
  <div class="page-wrap">
    <div class="panel" style="text-align: center; padding: 56px 24px">
      <div class="mono" style="font-size: 36px; font-weight: 700; color: #1553C7; margin-bottom: 12px">{{ kind }}</div>
      <h1 style="font-size: 22px; line-height: 32px">{{ title }}</h1>
      <p class="muted" style="max-width: 520px; margin: 0 auto 24px">{{ desc }}</p>
      <div class="actions-row" style="justify-content: center">
        <el-button type="primary" @click="goHome">返回空间与导航</el-button>
        <el-button v-if="kind === '403'" @click="goLogin">切换账号登录</el-button>
      </div>
    </div>
  </div>
</template>
