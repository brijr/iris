// Read layout in the captured tab. No text, input values or HTML leave the page.
async ({ visible, inside, ready, masks, stable }) => {
  const root = document.documentElement
  const scroller = document.scrollingElement || root
  const box = e => {
    const { x, y, width, height } = e.getBoundingClientRect()
    return { x, y, width, height }
  }
  const painted = e => e.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })
    && e.getBoundingClientRect().width > 0 && e.getBoundingClientRect().height > 0
  function target(selector) {
    const e = document.querySelector(selector)
    if (!e) return { state: 'missing' }
    const r = e.getBoundingClientRect()
    const result = state => ({ state, rect: box(e) })
    if (!painted(e)) return result('hidden')
    if (r.left < -1 || r.right > root.clientWidth + 1 || r.top < -1 || r.bottom > innerHeight + 1)
      return result('outside')
    for (let p = e.parentElement; p && p !== root; p = p.parentElement) {
      const s = getComputedStyle(p)
      const b = p.getBoundingClientRect()
      const x = b.left + p.clientLeft, y = b.top + p.clientTop
      if ((s.overflowX !== 'visible' && (r.left < x-1 || r.right > x+p.clientWidth+1)) ||
          (s.overflowY !== 'visible' && (r.top < y-1 || r.bottom > y+p.clientHeight+1)))
        return result('clipped')
    }
    const hit = document.elementFromPoint(r.left+r.width/2, r.top+r.height/2)
    return result(hit && e.contains(hit) ? 'inside' : 'center_obstructed')
  }
  const sample = () => ({
    client_width: root.clientWidth,
    scroll_width: scroller.scrollWidth,
    scroll_x: scrollX, scroll_y: scrollY,
    document_height: scroller.scrollHeight,
    viewport_height: innerHeight,
    targets: [...visible, ...inside].map(target)
  })
  let data = sample()
  if (stable) {
    let settled = false
    for (let n = 0; n < 8; n++) {
      await new Promise(resolve => requestAnimationFrame(resolve))
      const next = sample()
      if (JSON.stringify(next) === JSON.stringify(data)) { settled = true; break }
      data = next
    }
    if (!settled) throw Error('layout_unstable')
  }
  if (ready && !document.querySelector(ready)) throw Error('state_missing')
  if (masks.some(selector => !document.querySelector(selector))) throw Error('missing_mask')
  if (!document.body || (!document.body.innerText.trim() &&
      !Array.from(document.body.children).some(painted))) throw Error('empty_document')
  if (Array.from(document.fonts).some(f => f.status === 'error')) throw Error('font_unavailable')
  const nav = performance.getEntriesByType('navigation')[0]
  if (nav && nav.responseStatus >= 400) throw Error('http_error')
  if (location.protocol === 'chrome-error:') throw Error('navigation_failed')
  const clipped = e => ['clip','hidden'].includes(getComputedStyle(e).overflowX)
  const warnings = []
  if (clipped(root) || clipped(document.body)) warnings.push('root_clipping')
  if (Math.abs(root.clientWidth - innerWidth) > 30 || (visualViewport && visualViewport.scale < 0.99))
    warnings.push('scaled_viewport')
  if (Array.from(document.images).some(i => {
    const r = i.getBoundingClientRect()
    return painted(i) && r.bottom > 0 && r.top < innerHeight && r.right > 0 &&
      r.left < innerWidth && i.currentSrc && (!i.complete || !i.naturalWidth)
  })) warnings.push('image_unavailable')
  // Only suggest identifiers for nodes which can contribute to root overflow.
  let hint
  if (data.scroll_width > data.client_width+1 && !masks.length) {
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT)
    let best = -1
    for (let i=0, e; i<2000 && (e = walker.nextNode()); i++) {
      if (!painted(e)) continue
      const r = e.getBoundingClientRect()
      const excess = Math.max(r.right+scrollX-root.clientWidth, -r.left-scrollX)
      if (excess <= 1 || excess < best) continue
      let blocked = false
      for (let p=e; p && p !== root; p=p.parentElement) {
        const s = getComputedStyle(p)
        if (s.position === 'fixed' || (p !== e && s.overflowX !== 'visible')) { blocked = true; break }
      }
      if (blocked) continue
      const valid = v => /^[a-zA-Z_][a-zA-Z0-9_-]{0,63}$/.test(v || '')
      const id = e.getAttribute('data-testid')
      const selector = valid(id) ? '[data-testid="'+id+'"]' : valid(e.id) ? '#'+e.id : undefined
      if (excess === best && hint?.selector && !selector) continue
      hint = { selector, rect: box(e) }
      best = excess
    }
  }
  const environment = {
    locale: navigator.language,
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    dark: matchMedia('(prefers-color-scheme: dark)').matches,
    fonts: Array.from(document.fonts, f => [f.family,f.weight,f.style,f.status]).sort(),
    url: location.href
  }
  return { ...data, warnings, hint, environment }
}
