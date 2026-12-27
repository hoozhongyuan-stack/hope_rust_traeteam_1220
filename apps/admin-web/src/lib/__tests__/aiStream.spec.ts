import { describe, expect, it } from 'vitest'
import {
  applyHistoryItems,
  applySseFrame,
  bubbleDisplayText,
  bubbleText,
  createStreamState,
  historyAfterSeq,
  normalizeStreamAfterParam,
  parseSseFrames,
  partialOrFallbackBody,
  resetStreamCursor,
  resetStreamState,
  streamAfterCursor,
  uniqueBubblesByMessage,
  type ChatBubble,
  type StreamState,
} from '../aiStream'
import { AiLocalValidationError } from '../aiRules'

function makeBubble(overrides: Partial<ChatBubble> = {}): ChatBubble {
  return {
    messageId: 'm-default',
    seq: 1,
    role: 'assistant',
    body: null,
    liveText: '',
    state: 'generating',
    streaming: true,
    citations: [],
    ...overrides,
  }
}

describe('CT-10 / UI-12-05/06/07 parseSseFrames SSE 帧解析', () => {
  it('CT-10 解析 id/event/data、多行 data 拼接、CRLF 与 CR 换行、单空格剥离', () => {
    const raw = 'id: evt-1\r\nevent: message\r\ndata: {"a":1,\r\ndata: "b":2}\r\n\r\nid: evt-2\revent: delta\rdata:  spaced\r\n\r\n'
    const { frames, rest } = parseSseFrames(raw)
    expect(rest).toBe('')
    expect(frames).toHaveLength(2)
    expect(frames[0]).toEqual({ id: 'evt-1', event: 'message', data: '{"a":1,\n"b":2}' })
    expect(frames[1]).toEqual({ id: 'evt-2', event: 'delta', data: ' spaced' })

    const noSpace = parseSseFrames('data:nospace\n\n')
    expect(noSpace.frames[0]).toEqual({ data: 'nospace' })
    expect('id' in noSpace.frames[0]!).toBe(false)
    expect('event' in noSpace.frames[0]!).toBe(false)
  })

  it('CT-10 注释心跳/无 data 块忽略、\\0 的 id 忽略、无冒号行按空值字段处理', () => {
    const raw = ': keep-alive\n\nevent: only-event\n\nid: abc\0def\ndata: ok\n\nretry: 3000\ndata\n\n'
    const { frames, rest } = parseSseFrames(raw)
    expect(rest).toBe('')
    expect(frames).toHaveLength(2)
    expect(frames[0]).toEqual({ data: 'ok' })
    expect(frames[1]).toEqual({ data: '' })

    expect(parseSseFrames('').frames).toEqual([])
    expect(parseSseFrames('\n\n\n\n').frames).toEqual([])
    // 字段行包含空格或非 data 字段
    expect(parseSseFrames('  \ndata: x\n\n').frames[0]).toEqual({ data: 'x' })
    // flush 时块尾带单个 \n 产生空行被跳过
    expect(parseSseFrames('data: tail\n', true)).toEqual({ frames: [{ data: 'tail' }], rest: '' })
  })

  it('CT-10 末尾不完整帧保留在 rest 缓冲，拼接后续分片后再解析；flush 强制输出残余帧', () => {
    const part1 = parseSseFrames('data: {"seq":1}\n\ndata: {"seq"')
    expect(part1.frames).toHaveLength(1)
    expect(part1.frames[0]?.data).toBe('{"seq":1}')
    expect(part1.rest).toBe('data: {"seq"')

    const part2 = parseSseFrames(`${part1.rest}:2}\n\n`)
    expect(part2.rest).toBe('')
    expect(part2.frames).toHaveLength(1)
    expect(JSON.parse(part2.frames[0]!.data)).toEqual({ seq: 2 })

    const flushed = parseSseFrames('data: unfinished-no-separator', true)
    expect(flushed.frames).toEqual([{ data: 'unfinished-no-separator' }])
    expect(flushed.rest).toBe('')
  })
})

describe('CT-10 createStreamState / resetStreamState / bubbleText', () => {
  it('CT-10 初始状态与重置清空所有游标、去重表和气泡', () => {
    const s = createStreamState()
    expect(s).toEqual({ bubbles: [], processedEventIds: [], lastEventCursor: '', lastMessageSeq: 0, streamEnded: false })

    s.bubbles.push(makeBubble())
    s.processedEventIds.push('e1')
    s.lastEventCursor = 'e1'
    s.lastMessageSeq = 9
    s.streamEnded = true
    resetStreamState(s)
    expect(s).toEqual({ bubbles: [], processedEventIds: [], lastEventCursor: '', lastMessageSeq: 0, streamEnded: false })

    expect(bubbleText(makeBubble({ body: '权威', liveText: '流式' }))).toBe('权威')
    expect(bubbleDisplayText(makeBubble({ body: null, liveText: '流式' }))).toBe('流式')
    expect(bubbleText(makeBubble({ body: '', liveText: '流式' }))).toBe('')
  })
})

describe('CT-10 / UI-12-07 applySseFrame 去重、增量归并与终态处理', () => {
  it('CT-10 非法 JSON 与非对象 JSON（数组/null/数字/字符串）忽略且不产生气泡', () => {
    const s = createStreamState()
    for (const data of ['{bad-json', '[1,2]', 'null', '123', '"str"']) {
      expect(applySseFrame(s, { data })).toEqual({
        duplicate: false, changed: false, needsSync: false, streamEnded: false, ignored: true,
      })
    }
    expect(s.bubbles).toEqual([])
  })

  it('CT-10 无 message_id 的 done 事件标记流结束并按 event_id 去重；普通元数据事件不生成空气泡', () => {
    const s = createStreamState()
    // 非 done 元数据事件（带 event_id）
    const meta = applySseFrame(s, { id: 'meta-1', event: 'heartbeat', data: '{"kind":"ping"}' })
    expect(meta).toEqual({ duplicate: false, changed: false, needsSync: false, streamEnded: false, ignored: false })
    expect(s.lastEventCursor).toBe('')
    expect(streamAfterCursor(s)).toBe('0')
    expect(s.bubbles).toEqual([])
    expect(applySseFrame(s, { id: 'meta-1', event: 'heartbeat', data: '{"kind":"ping"}' }).duplicate).toBe(true)

    // 无 event_id 的元数据事件：不更新 lastEventCursor、不进 processedEventIds
    const metaNoId = applySseFrame(s, { data: '{}' })
    expect(metaNoId.duplicate).toBe(false)
    expect(s.lastEventCursor).toBe('')
    expect(s.processedEventIds).toEqual(['meta-1'])

    // done 无 message_id（frame.event = 'done'，payload 无 kind）
    const done1 = applySseFrame(s, { id: 'done-1', event: 'done', data: '{}' })
    expect(done1).toEqual({ duplicate: false, changed: true, needsSync: true, streamEnded: true, ignored: false })
    expect(s.streamEnded).toBe(true)
    expect(applySseFrame(s, { id: 'done-1', event: 'done', data: '{}' })).toEqual({
      duplicate: true, changed: false, needsSync: false, streamEnded: true, ignored: false,
    })
    // payload.kind === 'done' 但无 frame.event 且无 event_id → 每次均视为非重复终态信号
    const doneNoId = applySseFrame(s, { data: '{"kind":"done"}' })
    expect(doneNoId.duplicate).toBe(false)
    expect(doneNoId.streamEnded).toBe(true)
  })

  it('CT-10 done 无 message_id 时 advanceNumericCursor 在数字游标下同步 lastMessageSeq', () => {
    const s: StreamState = { ...createStreamState(), lastMessageSeq: 4, lastEventCursor: '' }
    applySseFrame(s, { data: '{"kind":"done"}' })
    expect(s.lastEventCursor).toBe('4')

    // lastEventCursor 若意外为非数字事件标识，done 时归一为非负整数消息序号游标
    const s2: StreamState = { ...createStreamState(), lastMessageSeq: 6, lastEventCursor: 'evt-99' }
    applySseFrame(s2, { data: '{"kind":"done"}' })
    expect(s2.lastEventCursor).toBe('6')
    expect(streamAfterCursor(s2)).toBe('6')
  })

  it('CT-10 增量 text 追加、body 快照替换不重复、event_id 重复丢弃且不覆盖最新游标', () => {
    const s = createStreamState()
    const r1 = applySseFrame(s, { id: 'e1', event: 'message', data: JSON.stringify({ message_id: 'm1', text: '你好', seq: 1 }) })
    expect(r1.duplicate).toBe(false)
    expect(r1.streamEnded).toBe(false)
    expect(s.bubbles).toHaveLength(1)
    expect(s.bubbles[0]).toMatchObject({ messageId: 'm1', role: 'assistant', body: null, liveText: '你好', seq: 1, state: 'generating', streaming: true })
    expect(bubbleText(s.bubbles[0]!)).toBe('你好')
    expect(s.lastEventCursor).toBe('1')

    applySseFrame(s, { data: JSON.stringify({ message_id: 'm1', text: '世界', event_id: 'e2' }) })
    expect(s.bubbles[0]?.liveText).toBe('你好世界')
    expect(s.lastEventCursor).toBe('1')
    expect(s.processedEventIds).toContain('e2')

    // 重放旧事件 e1：重复且不回退游标、不追加文本
    const replayOld = applySseFrame(s, { id: 'e1', data: JSON.stringify({ message_id: 'm1', text: '你好' }) })
    expect(replayOld.duplicate).toBe(true)
    expect(s.bubbles[0]?.liveText).toBe('你好世界')
    expect(s.lastEventCursor).toBe('1')

    // 数字 event_id / frame.id（后端真实 SSE id 为 seq）单调推进游标且不回退
    applySseFrame(s, { id: '5', data: JSON.stringify({ message_id: 'm1', text: '！', event_id: '5', seq: 5 }) })
    expect(s.lastEventCursor).toBe('5')
    applySseFrame(s, { id: '3', data: JSON.stringify({ message_id: 'm1', text: '旧', event_id: '3', seq: 3 }) })
    expect(s.lastEventCursor).toBe('5')

    // body 快照替换 liveText（不追加 payload.text）
    applySseFrame(s, { data: JSON.stringify({ message_id: 'm1', body: '完整快照', text: '不应拼接', event_id: 'e3' }) })
    expect(s.bubbles[0]?.liveText).toBe('完整快照')

    // 空 body 字符串不视为快照，回退到 text 追加；无 text 字段时保持不变
    applySseFrame(s, { data: JSON.stringify({ message_id: 'm1', body: '', event_id: 'e4' }) })
    expect(s.bubbles[0]?.liveText).toBe('完整快照')
  })

  it('CT-10 message_id 回退到 item.message_id、event_id/role/seq/citations 归一与排序', () => {
    const s = createStreamState()
    applySseFrame(s, { data: JSON.stringify({ item: { message_id: 'b-msg' }, seq: 5, role: 'assistant', text: 'B' }) })
    applySseFrame(s, { data: JSON.stringify({ item: { message_id: 'a-msg' }, seq: 5, role: 'assistant', text: 'A' }) })
    // 同 seq 按 messageId 字典序
    expect(s.bubbles.map((b) => b.messageId)).toEqual(['a-msg', 'b-msg'])

    // item 非对象（字符串）且无 message_id → 走元数据分支
    applySseFrame(s, { data: JSON.stringify({ item: 'not-object', event_id: 'meta-ev' }) })
    expect(s.bubbles).toHaveLength(2)

    // message_id 为 '' 时即使 item.message_id 存在也不取（?? 不跳过空串），走元数据分支
    applySseFrame(s, { data: JSON.stringify({ message_id: '', item: { message_id: 'ignored' } }) })
    expect(s.bubbles).toHaveLength(2)

    // 已有气泡收到非正数或非有限 seq 不覆盖原 seq；新气泡 seq 缺省按 bubbles.length+1，seq:0 保留 0
    applySseFrame(s, { data: JSON.stringify({ message_id: 'b-msg', seq: -10, role: '', text: '' }) })
    expect(s.bubbles.find((b) => b.messageId === 'b-msg')?.seq).toBe(5)
    applySseFrame(s, { data: JSON.stringify({ message_id: 'b-msg', seq: 1e999 }) })
    expect(s.bubbles.find((b) => b.messageId === 'b-msg')?.seq).toBe(5)

    applySseFrame(s, { data: JSON.stringify({ message_id: 'c-new', role: 'staff', citations: [{ source_available: false, label: '秘密' }] }) })
    const cNew = s.bubbles.find((b) => b.messageId === 'c-new')
    expect(cNew?.seq).toBe(3) // state.bubbles.length(2) + 1
    expect(cNew?.role).toBe('staff')
    expect(cNew?.citations[0]).toMatchObject({ label: '引用已失效', sourceAvailable: false })

    applySseFrame(s, { data: JSON.stringify({ message_id: 'zero-seq', seq: 0 }) })
    expect(s.bubbles.find((b) => b.messageId === 'zero-seq')?.seq).toBe(0)

    // citations 非数组不覆盖已有 citations；event_id 非字符串回退 frame.id
    applySseFrame(s, { id: 'frame-id-fallback', data: JSON.stringify({ message_id: 'c-new', event_id: 123, citations: 'bad' }) })
    expect(s.processedEventIds).toContain('frame-id-fallback')
    expect(s.bubbles.find((b) => b.messageId === 'c-new')?.citations).toHaveLength(1)
  })

  it('CT-10 done（三种触发途径）/ failed / 自定义 state 的 bubble 状态与 needsSync/streamEnded 返回', () => {
    const s = createStreamState()

    // kind === 'done'
    const d1 = applySseFrame(s, { data: JSON.stringify({ message_id: 'm-done1', seq: 1, text: '内容1', kind: 'done' }) })
    expect(d1).toMatchObject({ duplicate: false, changed: true, needsSync: true, streamEnded: true, ignored: false })
    expect(s.bubbles[0]).toMatchObject({ body: '内容1', liveText: '内容1', state: 'done', streaming: false })
    expect(s.lastMessageSeq).toBe(1)
    expect(s.streamEnded).toBe(true)

    // frame.event === 'done' 但 payload.kind 非 done → needsSync 为 false（kind !== 'done'）
    const d2 = applySseFrame(s, { event: 'done', data: JSON.stringify({ message_id: 'm-done2', seq: 2, text: '内容2', kind: 'custom' }) })
    expect(d2.needsSync).toBe(false)
    expect(d2.streamEnded).toBe(true)
    expect(s.bubbles.find((b) => b.messageId === 'm-done2')).toMatchObject({ body: '内容2', state: 'done', streaming: false })

    // payload.state === 'done'（body 快照非空，bubble.body 已非 null 时替换）
    const d3 = applySseFrame(s, { data: JSON.stringify({ message_id: 'm-done2', seq: 2, body: '更新快照', state: 'done' }) })
    expect(d3.needsSync).toBe(false)
    expect(s.bubbles.find((b) => b.messageId === 'm-done2')?.body).toBe('更新快照')

    // 已落地 body 非 null 后再收无快照 done，仅追加 liveText，不覆盖已落地 body
    applySseFrame(s, { data: JSON.stringify({ message_id: 'm-done2', text: '尾巴', kind: 'done' }) })
    const mDone2 = s.bubbles.find((b) => b.messageId === 'm-done2')!
    expect(mDone2.liveText).toBe('更新快照尾巴')
    expect(mDone2.body).toBe('更新快照')
    // seq 不大于 lastMessageSeq 时不推进 lastMessageSeq
    expect(s.lastMessageSeq).toBe(2)

    // failed：liveText 非空时 body=liveText；liveText 为空时 body=null
    const f1 = applySseFrame(s, { data: JSON.stringify({ message_id: 'm-f1', seq: 3, text: '部分', state: 'failed' }) })
    expect(f1).toMatchObject({ needsSync: true, streamEnded: true })
    expect(s.bubbles.find((b) => b.messageId === 'm-f1')).toMatchObject({ state: 'failed', body: '部分', streaming: false })
    expect(s.lastMessageSeq).toBe(3)

    applySseFrame(s, { data: JSON.stringify({ message_id: 'm-f2', seq: 4, state: 'failed' }) })
    expect(s.bubbles.find((b) => b.messageId === 'm-f2')?.body).toBeNull()
    expect(s.lastMessageSeq).toBe(4)
    expect(s.streamEnded).toBe(true) // failed 分支自身不置 state.streamEnded（上面已为 true），仅校验返回 streamEnded=true

    // 自定义非 generating state：streaming=true → streamEnded=false
    const custom = applySseFrame(s, { data: JSON.stringify({ message_id: 'm-cust', seq: 1, state: 'thinking' }) })
    expect(custom.streamEnded).toBe(false)
    expect(s.bubbles.find((b) => b.messageId === 'm-cust')).toMatchObject({ state: 'thinking', streaming: true })
  })

  it('CT-10 processedEventIds 去重表上限 500 条（FIFO 淘汰最旧记录）', () => {
    const s = createStreamState()
    for (let i = 1; i <= 505; i += 1) {
      applySseFrame(s, { data: JSON.stringify({ event_id: `ev-${i}`, message_id: 'm-cap', text: '' }) })
    }
    expect(s.processedEventIds).toHaveLength(500)
    expect(s.processedEventIds[0]).toBe('ev-6')
    expect(s.processedEventIds.at(-1)).toBe('ev-505')
    expect(s.bubbles).toHaveLength(1)
  })
})

describe('CT-10 / API-12-025 applyHistoryItems 权威消息归并与游标推进', () => {
  it('API-12-025 非数组输入、空元素跳过、重复 message_id 归一与幂等 changed 计数', () => {
    const s = createStreamState()
    s.bubbles.push(makeBubble({ messageId: 'local-1', localOnly: true, seq: 99 }))
    expect(applyHistoryItems(s, null)).toBe(0)
    expect(applyHistoryItems(s, { items: [] })).toBe(0)
    expect(s.bubbles).toHaveLength(1)

    const items = [
      null, 'str', 123,
      { message_id: 'm1', seq: 2, role: 'assistant', body: 'v1', state: 'done' },
      { message_id: 'm1', seq: 2, role: 'assistant', body: 'v2', state: 'done' },
      { message_id: 'm2', seq: 1, role: 'user', body: null, state: 'generating' },
    ]
    const changed = applyHistoryItems(s, items)
    expect(changed).toBe(3) // m1 新增(v1)、m1 同帧内更新(v2)（旧 v1 != v2）、m2 新增
    // m1 只有 1 个气泡且为最后一次 v2；local-1 因 preserveLocal 默认 true 保留
    expect(s.bubbles.map((b) => b.messageId)).toEqual(['m2', 'm1', 'local-1'])
    expect(s.bubbles.find((b) => b.messageId === 'm1')?.body).toBe('v2')
    // m2 为 generating 不推进 lastMessageSeq；m1 seq=2 非 generating → lastMessageSeq=2
    expect(s.lastMessageSeq).toBe(2)
    expect(s.lastEventCursor).toBe('2')

    // 再次应用完全相同的权威 body/state → changed 为 0
    expect(applyHistoryItems(s, [
      { message_id: 'm1', seq: 2, role: 'assistant', body: 'v2', state: 'done' },
    ])).toBe(0)

    // 权威 body 与 citations 替换本地流式预览与旧引用
    const s2 = createStreamState()
    applySseFrame(s2, { data: JSON.stringify({ message_id: 'm9', seq: 4, text: '半截回答', citations: [{ id: 'c1', source_available: true, label: '旧引用' }] }) })
    applyHistoryItems(s2, [{
      message_id: 'm9', seq: 4, role: 'assistant', body: '服务端权威全文', state: 'done',
      citations: [{ id: 'c2', source_available: true, label: '权威引用', locator: 'P1' }],
    }])
    expect(s2.bubbles).toHaveLength(1)
    expect(s2.bubbles[0]).toMatchObject({ body: '服务端权威全文', liveText: '服务端权威全文', streaming: false, state: 'done', localOnly: false })
    expect(s2.bubbles[0]?.citations[0]?.label).toBe('权威引用')
  })

  it('API-12-025 body 为 null 时保留已有流式预览，服务端空 citations 回退旧引用；preserveLocal=false 丢弃本地项', () => {
    const s = createStreamState()
    const existing = makeBubble({
      messageId: 'm1', seq: 1, body: '原body', liveText: '原live', state: 'generating',
      citations: [{ id: 'c1', label: '已有引用', locator: null, revisionId: null, sourceAvailable: true }],
    })
    s.bubbles.push(existing, makeBubble({ messageId: 'local-only', seq: 50, localOnly: true }))

    // 新项 body=null → next.liveText 取 existing.liveText('原live')，oldBody('原body') !== newBody('原live') → changed+1
    applyHistoryItems(s, [{ message_id: 'm1', seq: 1, body: null, state: 'generating', citations: [] }])
    const m1 = s.bubbles.find((b) => b.messageId === 'm1')!
    expect(m1.body).toBeNull()
    expect(m1.liveText).toBe('原live')
    expect(m1.citations).toHaveLength(1)
    // 全部 generating → lastMessageSeq 仍为 0
    expect(s.lastMessageSeq).toBe(0)
    expect(s.bubbles.some((b) => b.messageId === 'local-only')).toBe(true)

    // existing.body 为 null 且 liveText 与 next.liveText 相等、state 相同 → changed 不增加
    expect(applyHistoryItems(s, [{ message_id: 'm1', seq: 1, body: null, state: 'generating' }])).toBe(0)

    // preserveLocal: false 丢弃服务端列表中不存在的旧气泡
    applyHistoryItems(s, [{ message_id: 'm1', seq: 1, body: '落地', state: 'done' }], { preserveLocal: false })
    expect(s.bubbles.map((b) => b.messageId)).toEqual(['m1'])
  })

  it('API-12-025 / API-12-029 lastEventCursor 恒为非负整数字符串（非数字 event_id 回退数字 seq），streamAfterCursor 可直接作为 after', () => {
    const s = createStreamState()
    applySseFrame(s, { data: JSON.stringify({ event_id: 'evt-abc', message_id: 'm1', seq: 1, text: 'x' }) })
    applyHistoryItems(s, [{ message_id: 'm1', seq: 1, body: '全文', state: 'done' }])
    expect(s.lastEventCursor).toBe('1')
    expect(streamAfterCursor(s)).toBe('1')
    expect(() => normalizeStreamAfterParam(streamAfterCursor(s))).not.toThrow()
    expect(historyAfterSeq(s)).toBe(1)
  })

  it('API-12-029 / CT-10 后端真实帧格式（id 为数字 seq、event_id 为数字字符串、done 帧 event_id=done）游标推进与 after 校验', () => {
    const s = createStreamState()
    const raw = 'id: 1\nevent: message\ndata: {"seq":1,"event_id":"1","message_id":"m1","kind":"delta","text":"你好"}\n\nid: 2\nevent: message\ndata: {"seq":2,"event_id":"2","message_id":"m2","kind":"delta","text":"世界"}\n\nevent: done\ndata: {"event_id":"done","kind":"done","text":""}\n\n'
    const { frames, rest } = parseSseFrames(raw, true)
    expect(rest).toBe('')
    for (const f of frames) applySseFrame(s, f)
    expect(s.bubbles).toHaveLength(2)
    expect(s.streamEnded).toBe(true)
    expect(s.lastEventCursor).toBe('2')
    expect(streamAfterCursor(s)).toBe('2')
    expect(s.processedEventIds).toContain('done')

    // 重置游标不丢已有气泡，重拉按 message_id 去重
    resetStreamCursor(s)
    expect(streamAfterCursor(s)).toBe('0')
    expect(s.bubbles).toHaveLength(2)
    expect(s.streamEnded).toBe(false)
    for (const f of frames) applySseFrame(s, f)
    expect(s.bubbles).toHaveLength(2)
    expect(streamAfterCursor(s)).toBe('2')

    // normalizeStreamAfterParam：空串放行，非负整数原样返回，非法值抛 AiLocalValidationError
    expect(normalizeStreamAfterParam('')).toBe('')
    expect(normalizeStreamAfterParam(' 12 ')).toBe('12')
    expect(normalizeStreamAfterParam('0')).toBe('0')
    for (const bad of ['done', 'evt-1', '-1', '1.5', 'abc']) {
      expect(() => normalizeStreamAfterParam(bad)).toThrow(AiLocalValidationError)
    }
  })
})

describe('CT-10 / UI-12-07 断线重连 after 游标单调推进与气泡不重复契约', () => {
  it('CT-10 收到 seq=1,2 → 断线 → 从 after=2 重连收到 seq=2（重放）和 seq=3 → 气泡仍为 3 条不重复', () => {
    const s = createStreamState()
    expect(streamAfterCursor(s)).toBe('0')
    expect(historyAfterSeq(s)).toBe(0)

    // 1) 初始流收到 seq=1（id='1'）、seq=2（id='2'）两条已完成消息
    applySseFrame(s, { id: '1', event: 'message', data: JSON.stringify({ message_id: 'm1', seq: 1, role: 'user', body: '问题一', state: 'done' }) })
    applySseFrame(s, { id: '2', event: 'message', data: JSON.stringify({ message_id: 'm2', seq: 2, role: 'assistant', body: '回答二', state: 'done' }) })
    expect(s.bubbles).toHaveLength(2)
    const cursorAfterTwo = streamAfterCursor(s)
    expect(cursorAfterTwo).toBe('2')
    expect(historyAfterSeq(s)).toBe(2)

    // 2) 模拟断线，以 after=cursorAfterTwo（'2'）重连：先收到服务端重放的 seq=2 原帧
    const reconnectAfter = cursorAfterTwo
    expect(reconnectAfter).toBe('2')
    const replayExact = applySseFrame(s, { id: '2', event: 'message', data: JSON.stringify({ message_id: 'm2', seq: 2, role: 'assistant', body: '回答二', state: 'done' }) })
    expect(replayExact.duplicate).toBe(true)

    // 服务端补发同 seq=2 但分配了新事件游标的帧：按 message_id 归并到原气泡，body 快照替换不追加
    const replayNewCursor = applySseFrame(s, { id: 'cursor-replay-2', event: 'message', data: JSON.stringify({ message_id: 'm2', seq: 2, role: 'assistant', body: '回答二', state: 'done' }) })
    expect(replayNewCursor.duplicate).toBe(false)
    expect(s.bubbles).toHaveLength(2)
    expect(s.bubbles.find((b) => b.messageId === 'm2')?.liveText).toBe('回答二')

    // 3) 继续收到 seq=3 新消息
    applySseFrame(s, { id: '3', event: 'message', data: JSON.stringify({ message_id: 'm3', seq: 3, role: 'assistant', body: '回答三', state: 'done' }) })

    // 4) 再用 025 增量补拉 after=historyAfterSeq 权威落地（含 seq=2,3 重发 + citations）
    applyHistoryItems(s, [
      { message_id: 'm2', seq: 2, role: 'assistant', body: '回答二', state: 'done' },
      { message_id: 'm3', seq: 3, role: 'assistant', body: '回答三', state: 'done', citations: [{ source_available: true, label: '依据3' }] },
    ])

    expect(s.bubbles).toHaveLength(3)
    expect(uniqueBubblesByMessage(s)).toHaveLength(3)
    expect(s.bubbles.map((b) => b.messageId)).toEqual(['m1', 'm2', 'm3'])
    expect(s.bubbles.map((b) => bubbleText(b))).toEqual(['问题一', '回答二', '回答三'])
    expect(s.bubbles.map((b) => b.seq)).toEqual([1, 2, 3])
    expect(historyAfterSeq(s)).toBe(3)
    // lastEventCursor 仍是最近一次非空事件游标（单调推进不回退到旧 seq）
    expect(streamAfterCursor(s).length).toBeGreaterThan(0)
  })

  it('CT-10 纯流式 text 增量气泡断线后用 025 权威历史对齐，气泡数与正文精确且不重复', () => {
    const s = createStreamState()
    // 无 id 的流式分片
    applySseFrame(s, { data: JSON.stringify({ message_id: 'm1', seq: 1, role: 'user', body: '问', state: 'done' }) })
    applySseFrame(s, { data: JSON.stringify({ message_id: 'm2', seq: 2, text: '你' }) })
    applySseFrame(s, { data: JSON.stringify({ message_id: 'm2', seq: 2, text: '好' }) })
    expect(streamAfterCursor(s)).toBe('2') // 无数字 event_id 时按已到达消息 seq 推进游标（单调不回退）
    expect(s.bubbles).toHaveLength(2)
    expect(bubbleText(s.bubbles[1]!)).toBe('你好')

    // 断线后 025 返回 seq>=1 的权威消息（m1 重发 + m2 完整正文）
    applyHistoryItems(s, [
      { message_id: 'm1', seq: 1, role: 'user', body: '问', state: 'done' },
      { message_id: 'm2', seq: 2, role: 'assistant', body: '你好，世界', state: 'done' },
    ])
    expect(s.bubbles).toHaveLength(2)
    expect(s.bubbles.map((b) => bubbleText(b))).toEqual(['问', '你好，世界'])
    expect(historyAfterSeq(s)).toBe(2)

    // 无游标全新状态 streamAfterCursor 回退 '0'
    expect(streamAfterCursor(createStreamState())).toBe('0')
  })

  it('CT-10 partialOrFallbackBody 优先 body，null/undefined 回退 text，非字符串 text 返回空串', () => {
    expect(partialOrFallbackBody({ body: '正文', text: '备用' })).toBe('正文')
    expect(partialOrFallbackBody({ body: 0 })).toBe('0')
    expect(partialOrFallbackBody({ body: null, text: '预览片段' })).toBe('预览片段')
    expect(partialOrFallbackBody({ body: undefined, text: 123 })).toBe('')
    expect(partialOrFallbackBody({})).toBe('')
  })
})
