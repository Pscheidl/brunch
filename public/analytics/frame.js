import { consent, consentKey, expiryKey, lifetime, publicPage, safeCampaign, safeReferrer, validId } from './public-page.js'

// Enhanced measurement runs in this empty document, apart from shop forms,
// links and browser history. Only explicit public page views enter the queue.
let id = ''
let lastPage = ''
function gtag() { window.dataLayer.push(arguments) }

function stop() {
  if (id) window['ga-disable-' + id] = true
}

function start(measurementId, page, referrer, title) {
  id = measurementId
  window.dataLayer = []
  window.gtag = gtag
  gtag('consent', 'default', {
    analytics_storage: 'granted', ad_storage: 'denied', ad_user_data: 'denied', ad_personalization: 'denied'
  })
  // Apply defaults before initialization so the loader never tracks its own frame URL.
  gtag('set', {
    send_page_view: false, allow_google_signals: false, allow_ad_personalization_signals: false,
    allow_user_provided_data_signals: false, cookie_domain: 'none', cookie_prefix: 'brunch',
    cookie_expires: lifetime, cookie_update: false, page_location: page, page_referrer: referrer, page_title: title
  })
  gtag('js', new Date())
  gtag('config', id, { send_page_view: false })
  const tag = document.createElement('script')
  tag.async = true
  tag.referrerPolicy = 'no-referrer'
  tag.src = 'https://www.googletagmanager.com/gtag/js?id=' + id
  document.head.append(tag)
}

window.addEventListener('storage', event => {
  if ([consentKey, expiryKey, null].includes(event.key) && consent() !== 'granted') stop()
})
window.addEventListener('message', event => {
  if (parent === window || parent !== top || event.source !== parent || event.origin !== location.origin) return
  const data = event.data
  if (data?.type !== 'brunch:page-view' || !validId(data.id) || consent() !== 'granted') return
  if (location.search || location.hash || !frameElement?.hasAttribute('data-analytics-frame')) return
  if (data.id !== parent.document.documentElement.dataset.analyticsMeasurementId) return
  const page = publicPage(parent.location.href)
  if (!page || data.page !== page || page === lastPage || (id && id !== data.id)) return
  const title = page.endsWith('/obchodni-podminky/') ? 'Obchodní podmínky | Brunch Éra'
    : new URL(page).search ? 'Detail produktu | Brunch Éra' : 'Brunch Éra'
  const referrer = safeReferrer(data.referrer)
  if (!id) start(data.id, page, referrer, title)
  const fields = { send_to: id, page_title: title, page_location: page, page_referrer: referrer }
  for (const key of ['campaign_source', 'campaign_medium', 'campaign_name']) {
    if (safeCampaign(data.campaign?.[key])) fields[key] = data.campaign[key]
  }
  lastPage = page
  gtag('event', 'page_view', fields)
})
