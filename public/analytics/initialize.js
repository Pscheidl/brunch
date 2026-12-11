// The server includes this classic script immediately before the async Google tag.
(() => {
  const id = document.documentElement.dataset.analyticsMeasurementId
  if (!/^G-[A-Z0-9]{1,62}$/.test(id)) return

  window['ga-disable-' + id] = true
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
  window.gtag('js', new Date())
  window.gtag('config', id, { send_page_view: false })

  const src = 'https://www.googletagmanager.com/gtag/js?id=' + id
  const loaded = new Promise(resolve => {
    function onLoad(event) {
      if (event.target instanceof HTMLScriptElement && event.target.src === src) {
        document.removeEventListener('load', onLoad, true)
        resolve()
      }
    }
    document.addEventListener('load', onLoad, true)
  })
  window.brunchAnalyticsTag = { id, loaded }
})()
