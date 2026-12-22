/* The camera rectangle on the first screen. It moves the way the app's does. */
(() => {
  'use strict'
  const cam = document.querySelector('.cam'), area = document.querySelector('.first .wrap')
  const idle = cam.querySelector('.idle'), go = cam.querySelector('button'), hint = document.querySelector('.hint')
  const sizes = [200, 252, 336]
  let size = 1, x = 0, y = 0, held = null, lastTap = 0

  const place = () => {
    cam.style.translate = '0 0'
    const c = cam.getBoundingClientRect(), a = area.getBoundingClientRect(), m = 12
    x = Math.min(Math.max(x, a.left + m - c.left), a.right - m - c.right)
    y = Math.min(Math.max(y, a.top + m - c.top), a.bottom - m - c.bottom)
    cam.style.translate = `${x}px ${y}px`
  }
  const resize = () => {
    size = (size + 1) % sizes.length
    cam.style.setProperty('--cam', `min(${sizes[size]}px, 100%)`)
    place()
  }

  cam.addEventListener('pointerdown', e => {
    if (e.button || e.target.closest('button')) return
    held = { x: e.clientX - x, y: e.clientY - y, moved: false }
    cam.setPointerCapture(e.pointerId)
    cam.classList.add('held')
  })
  cam.addEventListener('pointermove', e => {
    if (!held) return
    held.moved ||= Math.hypot(e.clientX - x - held.x, e.clientY - y - held.y) > 4
    x = e.clientX - held.x
    y = e.clientY - held.y
    place()
  })
  const drop = e => {
    if (!held) return
    const tap = !held.moved && e.type === 'pointerup'
    held = null
    cam.classList.remove('held')
    if (tap && e.timeStamp - lastTap < 350) { resize(); lastTap = 0 } else if (tap) lastTap = e.timeStamp
  }
  cam.addEventListener('pointerup', drop)
  cam.addEventListener('pointercancel', drop)
  cam.addEventListener('keydown', e => {
    if (e.target !== cam) return
    const step = { ArrowLeft: [-24, 0], ArrowRight: [24, 0], ArrowUp: [0, -24], ArrowDown: [0, 24] }[e.key]
    if (step) { x += step[0]; y += step[1]; place() } else if (e.key === 'Enter') resize(); else return
    e.preventDefault()
  })
  addEventListener('resize', place)

  go.addEventListener('click', async () => {
    go.disabled = true
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ video: { width: 1280, height: 720, facingMode: 'user' } })
      const v = document.createElement('video')
      v.muted = v.playsInline = v.autoplay = true
      v.setAttribute('aria-label', 'Your camera')
      v.srcObject = stream
      idle.replaceWith(v)
      cam.focus({ preventScroll: true })
      hint.textContent = 'That is you. Drag it anywhere, or double-click it for another size. The picture stays in this page.'
      // The camera light goes off when the first screen is gone, or the tab is.
      const stop = () => { stream.getTracks().forEach(t => t.stop()); v.replaceWith(idle); go.disabled = false }
      new IntersectionObserver((es, o) => { if (!es.at(-1).isIntersecting) { o.disconnect(); stop() } }).observe(area)
    } catch {
      hint.textContent = 'This browser gave no camera. You can still drag the rectangle, and double-click it for another size.'
      go.disabled = false
    }
  })
})()
