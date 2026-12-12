// Initialize consent before either Google library can process events.
(() => {
  const id = document.documentElement.dataset.analyticsMeasurementId
  if (!/^(?:G|GTM)-[A-Z0-9]{1,62}$/.test(id)) return
  const container = id.startsWith('GTM-')

  if (!container) window['ga-disable-' + id] = true
  window.dataLayer = window.dataLayer || []
  window.gtag = function () { window.dataLayer.push(arguments) }
  window.gtag('consent', 'default', {
    analytics_storage: 'denied', ad_storage: 'denied', ad_user_data: 'denied', ad_personalization: 'denied'
  })
  window.gtag('set', {
    send_page_view: false, allow_google_signals: false, allow_ad_personalization_signals: false,
    allow_user_provided_data_signals: false, cookie_domain: 'none', cookie_prefix: 'brunch',
    cookie_expires: 365 * 86400, cookie_update: false, page_location: location.origin + '/',
    page_referrer: '', page_title: 'Brunch Éra'
  })
  if (!container) {
    window.gtag('js', new Date())
    window.gtag('config', id, { send_page_view: false })
  }

  const src = 'https://www.googletagmanager.com/' + (container ? 'gtm.js' : 'gtag/js') + '?id=' + id
  const loaded = new Promise(resolve => {
    function onLoad(event) {
      if (event.target instanceof HTMLScriptElement && event.target.src === src) {
        document.removeEventListener('load', onLoad, true)
        resolve()
      }
    }
    document.addEventListener('load', onLoad, true)
  })
  let started = false
  function loadContainer() {
    if (!container || started) return
    started = true
    window.dataLayer.push({ 'gtm.start': Date.now(), event: 'gtm.js' })
    const script = document.createElement('script')
    script.async = true
    script.referrerPolicy = 'no-referrer'
    script.src = src
    document.head.append(script)
  }
  // Capture the checkout handoff before the storefront consumes its one-use
  // session keys. The first screen on these visits is a private dialog.
  let opensCheckout = false
  if (location.pathname === '/' && !location.search && !location.hash) {
    try {
      opensCheckout = ['brunch-payment-resume', 'brunch-team-import', 'brunch-selected-address', 'brunch-selected-billing']
        .some(key => Object.hasOwn(sessionStorage, key))
    } catch { /* No saved checkout when storage is disabled. */ }
  }
  window.brunchAnalyticsTag = { id, container, loaded, loadContainer, opensCheckout }
})()
