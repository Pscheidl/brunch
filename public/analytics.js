import { clearAnalyticsCookies, consent, consentKey, expiryKey, lifetime, publicPage, safeCampaign, safeReferrer, validId } from './analytics/public-page.js'

function run() {
  if (parent !== window) return
  const entry = new URL(performance.getEntriesByType('navigation')[0]?.name || location.href)
  let excluded = !publicPage(entry.href) || !publicPage(location.href)
  if (excluded) return

  const root = document.documentElement
  const campaign = {}
  for (const [parameter, field] of [['utm_source', 'campaign_source'], ['utm_medium', 'campaign_medium'], ['utm_campaign', 'campaign_name']]) {
    const value = entry.searchParams.get(parameter)
    if (safeCampaign(value)) campaign[field] = value
  }
  let id = ''
  let frame = null
  let ready = false
  let lastPage = ''
  let banner = null
  let opener = null
  let refusedHere = false

  function stop() {
    if (frame) {
      if (frame.contentWindow) frame.contentWindow['ga-disable-' + id] = true
      frame.remove()
      frame = null
    }
    ready = false
    lastPage = ''
    clearAnalyticsCookies()
  }

  function closeBanner() {
    banner?.remove()
    banner = null
    opener?.focus()
    opener = null
  }

  function choose(choice) {
    // Fail closed when this browser cannot save or read back the choice.
    let saved = false
    try {
      localStorage.setItem(expiryKey, String(Date.now() + lifetime * 1000))
      localStorage.setItem(consentKey, choice)
      saved = consent() === choice
    } catch {
      // Removal can still succeed when the storage quota prevents an update.
      try { localStorage.removeItem(consentKey) } catch { /* Storage is disabled. */ }
    }
    refusedHere = choice !== 'granted' || !saved
    if (refusedHere) stop()
    if (!saved && choice === 'granted') {
      banner.querySelector('[data-consent-status]').textContent = 'Prohlížeč neumožňuje uložit volbu. Měření zůstává vypnuté.'
      return
    }
    closeBanner()
    sync()
  }

  function showBanner(button) {
    if (!id || excluded) return
    if (button) opener = button
    if (!banner) {
      banner = document.createElement('section')
      banner.id = 'analytics-consent'
      banner.setAttribute('aria-labelledby', 'analytics-consent-title')
      banner.innerHTML = `<h2 id="analytics-consent-title" tabindex="-1">Měření návštěvnosti</h2>
        <p>Se souhlasem používáme cookies Google Analytics až po dobu jednoho roku ke zjištění, které stránky obchodu lidé navštěvují. Volbu můžete kdykoli změnit v zápatí.</p>
        <a href="https://policies.google.com/technologies/partner-sites?hl=cs" target="_blank" rel="noopener noreferrer">Jak Google používá údaje</a>
        <p data-consent-status role="status"></p><div class="analytics-actions"><button type="button" value="denied">Odmítnout</button><button type="button" value="granted">Povolit měření</button></div>`
      banner.addEventListener('click', event => {
        const action = event.target.closest('button')
        if (action) choose(action.value)
      })
      document.body.append(banner)
    }
    if (button) {
      banner.querySelector('[data-consent-status]').textContent = consent() === 'granted' && !refusedHere
        ? 'Měření je nyní povolené.' : 'Měření je nyní vypnuté.'
      banner.querySelector('h2').focus()
    }
  }

  function sync() {
    const page = publicPage(location.href)
    if (!page) {
      excluded = true
      root.removeAttribute('data-analytics-configured')
      closeBanner()
      stop()
      return
    }
    if (excluded || !id) return
    if (refusedHere || consent() !== 'granted') {
      stop()
      if (!refusedHere && !consent()) showBanner()
      return
    }
    if (!frame) {
      frame = document.createElement('iframe')
      frame.dataset.analyticsFrame = ''
      frame.tabIndex = -1
      frame.setAttribute('aria-hidden', 'true')
      frame.title = 'Google Analytics'
      frame.referrerPolicy = 'no-referrer'
      frame.src = '/analytics/frame.html'
      frame.addEventListener('load', event => {
        if (event.currentTarget !== frame) return
        ready = true
        sync()
      }, { once: true })
      document.body.append(frame)
    }
    if (!ready || lastPage === page) return
    frame.contentWindow.postMessage({
      type: 'brunch:page-view', id, page, referrer: lastPage || safeReferrer(document.referrer),
      campaign: lastPage ? {} : campaign
    }, location.origin)
    lastPage = page
  }

  function configure(value) {
    if (excluded) return
    const next = validId(value) ? value : ''
    if (next === id) {
      if (!id) clearAnalyticsCookies()
      return
    }
    if (id) stop()
    id = next
    root.toggleAttribute('data-analytics-configured', Boolean(id))
    if (id) sync()
    else closeBanner()
  }

  document.addEventListener('click', event => {
    const button = event.target.closest('[data-analytics-settings]')
    if (button) showBanner(button)
  })
  for (const name of ['brunch:public-page', 'popstate', 'hashchange', 'pageshow']) window.addEventListener(name, sync)
  document.addEventListener('visibilitychange', () => { if (!document.hidden) sync() })
  window.addEventListener('storage', event => {
    if ([consentKey, expiryKey, null].includes(event.key)) {
      refusedHere = false
      closeBanner()
      sync()
    }
  })
  if (location.pathname === '/') {
    const read = () => {
      if (root.hasAttribute('data-analytics-measurement-id')) configure(root.dataset.analyticsMeasurementId)
    }
    new MutationObserver(read).observe(root, { attributes: true, attributeFilter: ['data-analytics-measurement-id'] })
    read()
  } else {
    fetch('/api/settings', { credentials: 'same-origin', cache: 'no-store' })
      .then(response => response.ok ? response.json() : null)
      .then(settings => {
        if (!settings) return
        const value = settings.google_analytics_measurement_id
        root.dataset.analyticsMeasurementId = validId(value) ? value : ''
        configure(root.dataset.analyticsMeasurementId)
      })
      .catch(() => {})
  }
}

run()
