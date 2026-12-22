(function () {
  var t = localStorage.getItem('theme') || 'system'
  var dark = t === 'dark' || (t === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches)
  if (dark) document.documentElement.classList.add('dark')
  // Astryx draws native controls from data-theme; without it a dark OS darkens them on a light page.
  var mode = dark ? 'dark' : 'light'
  document.documentElement.setAttribute('data-theme', mode)
  // The browser's bars take the colour of the theme in use, not of the system's.
  document.querySelectorAll('meta[name="theme-color"]').forEach(function (meta) {
    meta.setAttribute('media', meta.getAttribute('data-scheme') === mode ? 'all' : 'not all')
  })
})()
