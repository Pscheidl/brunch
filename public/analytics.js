import { clearAnalyticsCookies, consent, consentKey, publicPage, safeCampaign, safeReferrer, validId } from './analytics/public-page.js'
import { purchaseQueue } from './analytics/purchases.js'

function run() {
  if (parent !== window) return
  const entry = new URL(performance.getEntriesByType('navigation')[0]?.name || location.href)
  let excluded = !publicPage(entry.href) || !publicPage(location.href)
  if (excluded) return

  const root = document.documentElement
  root.setAttribute('data-cookie-settings-ready', '')
  try {
    localStorage.removeItem('brunch-analytics-consent')
    localStorage.removeItem('brunch-analytics-consent-until')
  } catch { /* Storage is disabled. */ }
  const tag = window.brunchAnalyticsTag
  const purchases = purchaseQueue()
  let enteringCheckout = tag?.opensCheckout
  const initialId = root.dataset.analyticsMeasurementId
  const campaign = {}
  for (const [parameter, field] of [['utm_source', 'campaign_source'], ['utm_medium', 'campaign_medium'], ['utm_campaign', 'campaign_name']]) {
    const value = entry.searchParams.get(parameter)
    if (safeCampaign(value)) campaign[field] = value
  }
  let id = ''
  let ready = false
  let granted = false
  let lastPage = ''
  let banner = null
  let opener = null
  let refusedHere = false

  function stop() {
    if (tag && !tag.container) window['ga-disable-' + tag.id] = true
    if (granted) {
      window.gtag('consent', 'update', { analytics_storage: 'denied' })
      granted = false
    }
    lastPage = ''
    clearAnalyticsCookies()
  }

  function send(name, fields, ecommerce) {
    if (tag.container) {
      if (ecommerce) window.dataLayer.push({ ecommerce: null })
      window.dataLayer.push({
        event: name === 'page_view' ? 'brunch_page_view' : name, ...fields,
        ...(ecommerce ? { ecommerce } : {})
      })
    } else {
      // Enable only this explicit event. Automatic click, form and history
      // listeners must stay disabled, including while checkout is open.
      window['ga-disable-' + id] = false
      try {
        window.gtag('event', name, { send_to: id, ...fields, ...ecommerce })
      } finally {
        window['ga-disable-' + id] = true
      }
    }
  }

  function flushPurchases() {
    // Another tab can withdraw consent while this one waits for the order lock.
    if (!granted || refusedHere || consent() !== 'granted' || id !== tag?.id || excluded || !publicPage(location.href)) return
    purchases.flush(purchase => send('purchase', {
      page_location: location.origin + '/', page_title: 'Brunch Éra', page_referrer: ''
    }, purchase))
  }

  function closeBanner() {
    banner?.remove()
    banner = null
    opener?.focus()
    opener = null
  }

  function forgetBasket() {
    try {
      localStorage.removeItem('brunch-remember-cart-until')
      localStorage.removeItem('brunch-remembered-basket')
    } catch { /* Storage is disabled. */ }
  }

  function choose(choice) {
    // Fail closed when this browser cannot save or read back the choice.
    let saved = false
    try {
      localStorage.setItem(consentKey, choice)
      saved = consent() === choice
    } catch {
      // Removal can still succeed when the storage quota prevents an update.
      try { localStorage.removeItem(consentKey) } catch { /* Storage is disabled. */ }
    }
    refusedHere = !saved
    if (choice === 'denied') forgetBasket()
    window.dispatchEvent(new Event('brunch:cookie-consent'))
    if (!saved && choice === 'granted') {
      stop()
      banner.querySelector('[data-consent-status]').textContent = 'Prohlížeč neumožňuje uložit souhlas. Volitelné funkce zůstávají vypnuté.'
      return
    }
    closeBanner()
    sync()
  }

  function showBanner(button) {
    if (excluded) return
    if (button) opener = button
    if (!banner) {
      banner = document.createElement('section')
      banner.id = 'analytics-consent'
      banner.setAttribute('aria-labelledby', 'analytics-consent-title')
      banner.innerHTML = `<h2 id="analytics-consent-title" tabindex="-1">Souhlas s cookies</h2>
        <p>S vaším souhlasem si zapamatujeme obsah košíku až na 7 dní a povolíme další technické funkce webu.${id ? ' Pomocí Google Analytics také změříme návštěvnost a nákupy.' : ''}</p>
        <p data-consent-status role="status"></p><div class="analytics-actions"><button type="button" value="granted">Povolit</button><button type="button" value="denied">Odmítnout</button></div>`
      banner.addEventListener('click', event => {
        const action = event.target.closest('button')
        if (action) choose(action.value)
      })
      document.body.append(banner)
    }
    if (button) banner.querySelector('h2').focus()
  }

  function sync() {
    const page = publicPage(location.href)
    if (!page) {
      excluded = true
      root.removeAttribute('data-cookie-settings-ready')
      closeBanner()
      stop()
      return
    }
    if (excluded) return
    const choice = consent()
    if (!choice && !refusedHere) showBanner()
    if (choice && banner && !opener) closeBanner()
    if (choice === 'denied') forgetBasket()
    if (refusedHere || choice !== 'granted' || !id) {
      purchases.reset({ forgetHistory: refusedHere || choice !== 'granted' })
      stop()
      return
    }
    if (id !== tag?.id) return
    if (page !== location.origin + '/') enteringCheckout = false
    if (enteringCheckout && !purchases.pending) return
    if (tag.container) tag.loadContainer()
    if (!ready) return
    // The visitor may have withdrawn consent while the library was downloading.
    // Grant only after loading, using the choice read in this call.
    if (!granted) {
      window.gtag('consent', 'update', { analytics_storage: 'granted' })
      granted = true
      if (tag.container) window.dataLayer.push({ event: 'brunch_analytics_ready' })
    }
    if (purchases.pending) {
      // Serialize the lookup, dispatch and receipt write across checkout tabs.
      if (navigator.locks) navigator.locks.request('brunch-measured-purchases', flushPurchases).catch(flushPurchases)
      else flushPurchases()
    }
    if (enteringCheckout || lastPage === page || document.querySelector('dialog[open]:not(.product-dialog)')) return
    const title = page.endsWith('/obchodni-podminky/') ? 'Obchodní podmínky | Brunch Éra'
      : new URL(page).search ? 'Detail produktu | Brunch Éra' : 'Brunch Éra'
    const fields = {
      page_location: page, page_title: title, page_referrer: lastPage || safeReferrer(document.referrer),
      ...(lastPage ? {} : campaign)
    }
    send('page_view', fields)
    lastPage = page
  }

  function configure(value) {
    if (excluded) return
    const next = validId(value) ? value : ''
    if (id && id !== next) stop()
    id = next
    if (id && id !== (tag?.id ?? initialId)) {
      // The response's CSP and external script both belong to the previous setting.
      // Use the server-rendered head for the newly selected property.
      location.reload()
      return
    }
    sync()
  }

  document.addEventListener('click', event => {
    const button = event.target.closest('[data-analytics-settings]')
    if (button) showBanner(button)
  })
  window.addEventListener('brunch:purchase', event => {
    if (excluded || refusedHere || !id || consent() !== 'granted' || !publicPage(location.href)) return
    purchases.add(event.detail)
    sync()
  })
  for (const name of ['brunch:public-page', 'popstate', 'hashchange', 'pageshow']) window.addEventListener(name, sync)
  document.addEventListener('close', event => {
    if (event.target.matches?.('dialog.cart-dialog')) enteringCheckout = false
    sync()
  }, true)
  document.addEventListener('visibilitychange', () => { if (!document.hidden) sync() })
  window.addEventListener('storage', event => {
    if (event.key === consentKey || event.key === null) {
      refusedHere = false
      closeBanner()
      sync()
    }
  })
  tag?.loaded.then(() => {
    ready = true
    sync()
  })
  const read = () => configure(root.dataset.analyticsMeasurementId)
  new MutationObserver(read).observe(root, { attributes: true, attributeFilter: ['data-analytics-measurement-id'] })
  read()
}

run()
