/* Runs before the page paints: marks that scripts work, and names the visitor's system. */
(() => {
  const root = document.documentElement, ua = navigator.userAgent
  root.classList.add('js')
  // Android's name also says Linux, and an iPad calls itself a Mac.
  const os = /Android/.test(ua) ? 'android' : /iPhone|iPad|iPod/.test(ua) || (/Mac/.test(ua) && navigator.maxTouchPoints > 1) ? '' : /Windows/.test(ua) ? 'win' : /Mac/.test(ua) ? 'mac' : ''
  if (os) root.dataset.os = os
})()
