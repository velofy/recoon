/* The first screen: a living picture, a camera rectangle you can move, and a recorder that works.
   Everything happens in this page. Nothing is sent anywhere. */
(() => {
  'use strict'
  const $ = s => document.querySelector(s), stage = $('.stage'), art = $('.art'), x = art.getContext('2d', { alpha: false })
  const still = matchMedia('(prefers-reduced-motion: reduce)')
  let seen = true, recording = false, eye = { x: 0, y: 0, tx: 0, ty: 0 }, mouse = null

  /* ---------- The picture: six plates, each at its own distance ---------- */
  const W = 2400, H = 1500, plates = {}
  const names = [['sky', 0], ['far', .16], ['mast', .34], ['near', .34], ['shore', .62], ['front', 1]]
  let seed = 5; const R = (a, b) => a + (b - a) * ((seed = seed * 16807 % 2147483647) / 2147483647)
  const sparks = Array.from({ length: 46 }, () => ({ d: R(0, 1), o: R(-1, 1), p: R(0, 6.3), s: R(.5, 1.5) }))
  const flies = Array.from({ length: 16 }, () => ({ u: R(0, 1) < .5 ? R(.02, .30) : R(.72, .98), v: R(.80, .96), p: R(0, 6.3), s: R(.3, .9) }))
  const birds = Array.from({ length: 6 }, (_, i) => ({ dx: i * 26 + R(-7, 7), dy: Math.abs(i - 2) * 12 + R(-5, 5), p: R(0, 6.3), s: R(.8, 1.15) }))
  const glow = (c, X, Y, r, stops) => { const g = c.createRadialGradient(X, Y, 0, X, Y, r); stops.forEach(([p, s]) => g.addColorStop(p, s)); c.fillStyle = g; c.fillRect(X - r, Y - r, 2 * r, 2 * r) }

  function paint(t) {
    const w = art.width, h = art.height, k = Math.max(w * 1.05 / W, h * 1.05 / H), narrow = stage.clientWidth < 896
    const fx = narrow ? .53 : .5, x0 = -(W * k - w * 1.05) * fx - w * .025, y0 = h * 1.025 - H * k, sc = Math.max(0, scrollY) * w / stage.clientWidth
    const at = d => [x0 - eye.x * d * w * .036, y0 - eye.y * d * h * .016 + sc * (1 - d) * .30]
    const put = (n, d) => { const [a, b] = at(d); x.drawImage(plates[n], a, b, W * k, H * k) }
    x.globalCompositeOperation = 'source-over'; x.globalAlpha = 1
    for (const [n, d] of names) {
      const [a, b] = at(d), X = u => a + u * W * k, Y = v => b + v * H * k
      if (n === 'near') {
        // Mist between the ranges, and birds
        for (let i = 0; i < 4; i++) { const u = ((i * .31 + t * .0035 * (1 + i * .3)) % 1.3) - .15; x.save(); x.translate(X(u), Y(.660 + i * .012)); x.scale(1, .16); glow(x, 0, 0, W * k * (.16 + i * .03), [[0, 'rgb(255 222 190 / .34)'], [1, 'rgb(255 222 190 / 0)']]); x.restore() }
        const bu = ((t * .0085 + .12) % 1.35) - .15; x.strokeStyle = '#1c3563'; x.lineCap = 'round'
        for (const f of birds) { const bx = X(bu) + f.dx * k * 1.6, by = Y(.44 + .02 * Math.sin(t * .22)) + f.dy * k * 1.6, s = 11 * k * f.s, up = Math.sin(t * 5.2 * f.s + f.p) * .7
          x.lineWidth = 2.6 * k; x.beginPath(); x.moveTo(bx - s, by - s * up); x.quadraticCurveTo(bx - s * .4, by - s * .32, bx, by); x.quadraticCurveTo(bx + s * .4, by - s * .32, bx + s, by - s * up); x.stroke() }
      }
      if (n === 'shore') {
        // Light on the water, under the sun
        x.globalCompositeOperation = 'lighter'
        for (const p of sparks) { const v = .765 + p.d * p.d * .20, on = Math.max(0, Math.sin(t * p.s * 1.7 + p.p)); if (on < .05) continue
          const len = (10 + p.d * 78) * k * (.5 + on * .5), sx = X(.613) + p.o * (24 + p.d * 270) * k; x.globalAlpha = on * .55; x.fillStyle = '#ffe0a8'; x.beginPath(); x.ellipse(sx, Y(v), len, (1 + p.d * 2.4) * k, 0, 0, 6.3); x.fill() }
        x.globalAlpha = 1; x.globalCompositeOperation = 'source-over'
      }
      put(n, d)
      if (n === 'sky') { x.globalCompositeOperation = 'screen'; glow(x, X(.6125), Y(.621), W * k * (.20 + .008 * Math.sin(t * .8)), [[0, 'rgb(255 214 140 / .42)'], [.35, 'rgb(255 170 130 / .16)'], [1, 'rgb(255 150 120 / 0)']]); x.globalCompositeOperation = 'source-over' }
      if (n === 'mast') { // The only red thing in the valley
        const bx = X(.868), by = Y(.5155), on = recording ? .55 + .45 * Math.sin(t * 4.5) : 0
        if (recording) glow(x, bx, by, 64 * k, [[0, `rgb(255 59 48 / ${.85 * on})`], [.3, `rgb(255 59 48 / ${.35 * on})`], [1, 'rgb(255 59 48 / 0)']])
        x.fillStyle = recording ? '#ff3b30' : '#2a4576'; x.beginPath(); x.arc(bx, by, 5.2 * k, 0, 6.3); x.fill()
      }
    }
    x.globalCompositeOperation = 'lighter'
    const [fa, fb] = at(.8)
    for (const f of flies) { const on = Math.max(0, Math.sin(t * f.s + f.p)); if (on < .05) continue
      glow(x, fa + (f.u + .012 * Math.sin(t * .31 * f.s + f.p * 2)) * W * k, fb + (f.v + .014 * Math.sin(t * .43 * f.s + f.p)) * H * k, 15 * k, [[0, `rgb(255 244 170 / ${on})`], [.22, `rgb(255 214 110 / ${on * .5})`], [1, 'rgb(255 200 90 / 0)']]) }
    x.globalCompositeOperation = 'source-over'
  }
  const fit = () => { const k = Math.min(devicePixelRatio || 1, 2, 2400 / stage.clientWidth, 2400 / stage.clientHeight), w = Math.round(stage.clientWidth * k), h = Math.round(stage.clientHeight * k); if (art.width !== w || art.height !== h) { art.width = w; art.height = h } }
  let ready = false, raf = 0
  const frame = now => {
    raf = 0
    if (!ready) return
    eye.x += (eye.tx - eye.x) * .06; eye.y += (eye.ty - eye.y) * .06
    fit(); paint(still.matches ? 3 : now / 1000)
    if (recording) film()
    if (seen && !document.hidden && (!still.matches || recording)) raf = requestAnimationFrame(frame)
  }
  const wake = () => { if (!raf) raf = requestAnimationFrame(frame) }
  const load = async () => {
    try {
      await Promise.all(names.map(async ([n]) => { const i = new Image(); i.src = `assets/${n}.webp`; await i.decode(); plates[n] = i }))
      ready = true; wake(); requestAnimationFrame(() => art.classList.add('on'))
    } catch { /* The still picture stays. */ }
  }
  document.readyState === 'complete' ? load() : addEventListener('load', load, { once: true })
  addEventListener('resize', wake); document.addEventListener('visibilitychange', wake); still.addEventListener('change', wake)
  if (still.matches) addEventListener('scroll', wake, { passive: true })
  addEventListener('pointermove', e => {
    if (e.pointerType !== 'mouse') return
    const b = stage.getBoundingClientRect(); mouse = { x: e.clientX - b.left, y: e.clientY - b.top }
    if (!still.matches) { eye.tx = e.clientX / innerWidth - .5; eye.ty = e.clientY / innerHeight - .5 }
  }, { passive: true })

  /* ---------- The camera rectangle ---------- */
  const cam = $('.cam'), idle = cam.querySelector('.idle'), go = idle.querySelector('button'), hint = $('.hint')
  const sizes = [200, 252, 336]
  let size = stage.clientWidth < 896 ? 0 : 1, cx = 0, cy = 0, held = null, lastTap = 0, stream = null, face = null
  const place = () => {
    cam.style.translate = '0 0'
    const c = cam.getBoundingClientRect(), a = stage.getBoundingClientRect(), m = 12
    cx = Math.min(Math.max(cx, a.left + m - c.left), a.right - m - c.right)
    cy = Math.min(Math.max(cy, a.top + m - c.top), a.bottom - m - c.bottom)
    cam.style.translate = `${cx}px ${cy}px`
  }
  const resize = () => { size = (size + 1) % sizes.length; cam.style.setProperty('--cam', `${sizes[size]}px`); place() }
  cam.addEventListener('pointerdown', e => {
    if (e.button || e.target.closest('button')) return
    held = { x: e.clientX - cx, y: e.clientY - cy, moved: false }
    cam.setPointerCapture(e.pointerId); cam.classList.add('held')
  })
  cam.addEventListener('pointermove', e => {
    if (!held) return
    held.moved ||= Math.hypot(e.clientX - cx - held.x, e.clientY - cy - held.y) > 4
    cx = e.clientX - held.x; cy = e.clientY - held.y; place()
  })
  const drop = e => {
    if (!held) return
    const tap = !held.moved && e.type === 'pointerup'
    held = null; cam.classList.remove('held')
    if (tap && e.timeStamp - lastTap < 350) { resize(); lastTap = 0 } else if (tap) lastTap = e.timeStamp
  }
  cam.addEventListener('pointerup', drop); cam.addEventListener('pointercancel', drop)
  cam.addEventListener('keydown', e => {
    if (e.target !== cam) return
    const step = { ArrowLeft: [-24, 0], ArrowRight: [24, 0], ArrowUp: [0, -24], ArrowDown: [0, 24] }[e.key]
    if (step) { cx += step[0]; cy += step[1]; place() } else if (e.key === 'Enter') resize(); else return
    e.preventDefault()
  })
  addEventListener('resize', place)
  const camOff = () => { if (!stream) return; stream.getTracks().forEach(t => t.stop()); stream = null; face.replaceWith(idle); face = null; go.disabled = false }
  go.addEventListener('click', async () => {
    go.disabled = true
    try {
      stream = await navigator.mediaDevices.getUserMedia({ video: { width: 1280, height: 720, facingMode: 'user' } })
      face = document.createElement('video'); face.muted = face.playsInline = face.autoplay = true
      face.setAttribute('aria-label', 'Your camera'); face.srcObject = stream
      idle.replaceWith(face); cam.focus({ preventScroll: true })
      hint.textContent = 'That’s you. Drag it anywhere, then press Record.'
    } catch { hint.textContent = 'This browser gave no camera. You can still drag the rectangle, and record.'; go.disabled = false }
  })

  /* ---------- The recorder ---------- */
  const bar = $('.rec'), count = $('.count'), time = bar.querySelector('time'), pause = bar.querySelector('.pause'), clip = $('.clip'), player = clip.querySelector('video'), save = clip.querySelector('[download]')
  const type = typeof MediaRecorder === 'function' && HTMLCanvasElement.prototype.captureStream && ['video/mp4;codecs=avc1.640028', 'video/mp4', 'video/webm;codecs=vp9', 'video/webm'].find(t => MediaRecorder.isTypeSupported(t))
  const LIMIT = 20000, out = document.createElement('canvas'), o = out.getContext('2d', { alpha: false })
  let maker = null, parts = [], spent = 0, since = 0, url = '', scale = 1, waiting = 0
  if (!type) bar.closest('.dock').hidden = true
  const clock = ms => `${Math.floor(ms / 60000)}:${String(Math.floor(ms / 1000) % 60).padStart(2, '0')}`
  const state = s => { bar.dataset.state = s }

  // The clip is drawn from the page itself: the picture, the words, the camera and the pointer. The bar is left out, as in the app.
  function words(el, s) {
    const cs = getComputedStyle(el), walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT)
    o.fillStyle = cs.color; o.textBaseline = 'alphabetic'
    for (let n; (n = walk.nextNode());) { const st = getComputedStyle(n.parentElement); if (st.display === 'none') continue
      o.font = `${st.fontWeight} ${st.fontSize} ${st.fontFamily}`
      for (const m of n.data.matchAll(/[^\s\u00a0]+/g)) { const r = document.createRange(); r.setStart(n, m.index); r.setEnd(n, m.index + m[0].length); const b = r.getBoundingClientRect(); if (!b.width) continue
        const q = o.measureText(m[0]); o.save(); o.translate(b.left - s.left, b.top - s.top + (b.height - q.fontBoundingBoxAscent - q.fontBoundingBoxDescent) / 2 + q.fontBoundingBoxAscent); o.scale(b.width / q.width, 1); o.fillText(m[0], 0, 0); o.restore() } }
  }
  function icon(svg, s) { const b = svg.getBoundingClientRect(), sym = document.querySelector(svg.querySelector('use').getAttribute('href')), vb = sym.viewBox.baseVal
    o.save(); o.translate(b.left - s.left, b.top - s.top); o.scale(b.width / vb.width, b.height / vb.height); o.fillStyle = getComputedStyle(svg).color; for (const p of sym.querySelectorAll('path')) o.fill(new Path2D(p.getAttribute('d')), p.getAttribute('fill-rule') || 'nonzero'); o.restore() }
  function film() {
    const s = stage.getBoundingClientRect()
    o.setTransform(1, 0, 0, 1, 0, 0); o.drawImage(art, 0, 0, out.width, out.height); o.setTransform(scale, 0, 0, scale, 0, 0)
    for (const b of stage.querySelectorAll('.hero .btn, .hint')) { const r = b.getBoundingClientRect(), cs = getComputedStyle(b); o.fillStyle = cs.backgroundColor; o.beginPath(); o.roundRect(r.left - s.left, r.top - s.top, r.width, r.height, Math.min(parseFloat(cs.borderRadius) || 0, r.height / 2)); o.fill() }
    for (const e of stage.querySelectorAll('.top a, .hero h1, .hero .lead, .hero .btn, .hint')) if (e.offsetParent) words(e, s)
    for (const v of stage.querySelectorAll('.top svg, .hero svg')) icon(v, s)
    const c = cam.getBoundingClientRect(), X = c.left - s.left, Y = c.top - s.top
    o.save(); o.shadowColor = 'rgb(2 10 20 / .5)'; o.shadowBlur = 30 * scale; o.shadowOffsetY = 12 * scale; o.fillStyle = '#fdf8ec'; o.beginPath(); o.roundRect(X, Y, c.width, c.height, 12); o.fill(); o.restore()
    o.save(); o.beginPath(); o.roundRect(X + 2, Y + 2, c.width - 4, c.height - 4, 10); o.clip(); o.fillStyle = '#061a2c'; o.fillRect(X, Y, c.width, c.height)
    if (face && face.videoWidth) { const k = Math.max(c.width / face.videoWidth, c.height / face.videoHeight), w = face.videoWidth * k, h = face.videoHeight * k; o.translate(X + c.width / 2, Y + c.height / 2); o.scale(-1, 1); o.drawImage(face, -w / 2, -h / 2, w, h) }
    else icon(idle.querySelector('svg'), s)
    o.restore()
    if (mouse) { o.save(); o.translate(mouse.x, mouse.y); o.scale(1.25, 1.25); o.fillStyle = '#000'; o.strokeStyle = '#fff'; o.lineWidth = 1.4; o.lineJoin = 'round'; const p = new Path2D('M0 0V15.500L3.600 12.200 5.900 17.600 8.300 16.600 6 11.300H11Z'); o.fill(p); o.stroke(p); o.restore() }
    const ms = maker && maker.state === 'recording' ? spent + performance.now() - since : spent
    time.textContent = clock(ms)
    if (ms >= LIMIT && maker?.state !== 'inactive') maker.stop()
  }
  async function start() {
    if (clip.open) clip.close()
    state('count')
    const mine = ++waiting
    for (const n of ['3', '2', '1']) { const e = document.createElement('span'); e.textContent = n; count.replaceChildren(e); await new Promise(r => setTimeout(r, 700)); if (mine !== waiting) return }
    count.replaceChildren()
    if (!ready || !seen) return state('idle')
    fit(); scale = Math.min(2, 1920 / stage.clientWidth, 1920 / stage.clientHeight)
    out.width = Math.round(stage.clientWidth * scale / 2) * 2; out.height = Math.round(stage.clientHeight * scale / 2) * 2
    parts = []; spent = 0; since = performance.now(); recording = true; film()
    try {
      maker = new MediaRecorder(out.captureStream(60), { mimeType: type, videoBitsPerSecond: 12e6 })
      maker.ondataavailable = e => e.data.size && parts.push(e.data); maker.onstop = done; maker.start(1000)
    } catch { recording = false; state('idle'); hint.textContent = 'This browser can’t record a page. The app can.'; return }
    state('rec'); wake(); bar.querySelector('.stop').focus({ preventScroll: true })
  }
  function done() {
    if (maker.state !== 'inactive') return
    recording = false; state('idle'); pause.textContent = 'Pause'
    if (url) URL.revokeObjectURL(url)
    const file = new Blob(parts, { type: type.split(';')[0] }); url = URL.createObjectURL(file)
    player.src = url; save.href = url; save.download = `Recoon demo.${type.includes('mp4') ? 'mp4' : 'webm'}`
    clip.querySelector('h2').textContent = `Your clip, ${clock(Math.max(1000, spent + (since ? performance.now() - since : 0)))}`
    clip.showModal(); player.play().catch(() => {})
  }
  const stop = () => { if (maker?.state && maker.state !== 'inactive') { if (maker.state === 'recording') { spent += performance.now() - since } since = 0; maker.stop() } }
  bar.querySelector('.start').addEventListener('click', start)
  bar.querySelector('.stop').addEventListener('click', stop)
  pause.addEventListener('click', () => {
    if (maker.state === 'recording') { spent += performance.now() - since; maker.pause(); state('paused'); pause.textContent = 'Resume' }
    else if (maker.state === 'paused') { since = performance.now(); maker.resume(); state('rec'); pause.textContent = 'Pause' }
  })
  clip.querySelector('.again').addEventListener('click', start)
  clip.querySelector('.shut').addEventListener('click', () => clip.close())
  clip.addEventListener('close', () => player.pause())

  // Out of sight, everything stops: the picture, the recording and the camera light.
  new IntersectionObserver(es => { seen = es.at(-1).isIntersecting; if (seen) return wake(); waiting++; count.replaceChildren(); if (bar.dataset.state === 'count') state('idle'); if (recording) stop(); camOff() }).observe(stage)

  /* ---------- Two pictures, one handle ---------- */
  const cut = $('.versus input'); cut.addEventListener('input', () => cut.parentElement.style.setProperty('--cut', cut.value + '%'))
})()
