<script setup lang="ts">
import type { NavItem, PortalPolicy, PublicContacts } from '#shared/types/cms'

withDefaults(
  defineProps<{
    brandName: string
    nav?: NavItem[]
    contacts: PublicContacts
    icp?: string
    copyright?: string
    portalPolicy?: PortalPolicy
  }>(),
  {
    nav: () => [],
    icp: '',
    copyright: '',
    portalPolicy: () => ({ enabled: true, registration: false, review: true }),
  },
)

const telHref = (p: string) => 'tel:' + p.replace(/[^0-9+]/g, '')
</script>

<template>
  <footer class="footer dark-zone">
    <div class="container">
      <div class="footer-grid">
        <div>
          <h2 style="font-size: 20px">{{ brandName }}</h2>
          <p style="line-height: 26px; max-width: 360px">
            专注软件产品与技术服务，提供标准化产品、行业解决方案与本地化技术支持。预约演示与在线咨询已接入企业客户服务流程。
          </p>
          <p v-if="contacts.addresses.length" style="font-size: 13px">
            办公地址：{{ contacts.addresses.join('；') }}
          </p>
        </div>

        <div>
          <h3>快速导航</h3>
          <ul>
            <li v-for="item in nav.slice(0, 6)" :key="item.href + item.label">
              <a :href="item.href" :target="item.external ? '_blank' : undefined" :rel="item.external ? 'noopener noreferrer' : undefined">{{ item.label }}</a>
            </li>
            <li v-if="!nav.length"><a href="/">返回首页</a></li>
          </ul>
        </div>

        <div>
          <h3>服务与支持</h3>
          <ul>
            <li><a href="/products">产品中心</a></li>
            <li><a href="/contact">预约演示与咨询</a></li>
            <li><a href="/service">人工咨询与留言</a></li>
            <li><a href="/search">站内搜索</a></li>
            <li v-if="portalPolicy.enabled"><a href="/portal">客户服务中心</a></li>
          </ul>
        </div>

        <div>
          <h3>联系我们</h3>
          <ul>
            <li v-for="p in contacts.phones" :key="p">咨询热线：<a :href="telHref(p)">{{ p }}</a></li>
            <li v-for="e in contacts.emails" :key="e">电子邮箱：<a :href="'mailto:' + e">{{ e }}</a></li>
            <li v-if="contacts.wechat">微信号：{{ contacts.wechat }}</li>
            <li v-if="!contacts.phones.length && !contacts.emails.length">欢迎通过在线表单留下需求，顾问将尽快与您联系。</li>
          </ul>
        </div>
      </div>

      <div class="footer-bottom">
        <span>{{ copyright || `© ${brandName} 版权所有` }}</span>
        <span>
          <span v-if="icp" style="margin-right: 12px">{{ icp }}</span>
          <span>时间基准：北京时间（UTC+8）</span>
        </span>
      </div>
    </div>
  </footer>
</template>
