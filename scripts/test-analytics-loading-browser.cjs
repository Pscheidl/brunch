// Run after building the WASM shop. All browser requests are intercepted.
const { chromium } = require('playwright')
const assert = require('node:assert/strict')
const fs = require('node:fs/promises')
const path = require('node:path')

const shopUrl = 'https://brunch.example.test'
const id = 'GTM-LOAD123'
const loader = 'https://www.googletagmanager.com/gtm.js?id=' + id
const product = {
  id: 1, name: 'Svačinový box', description: 'Svačina', category: 'Slané', tag: '', weight: '100 g',
  price_cents: 12000, ingredients: '', allergens: '', image: '', active: true, stock: 99, version: 1
}
const orderNumber = 'BR-00000001'

// Replay consent commands and events in the order that a delayed GTM script
// receives them. A container can act on its initial gtm.js event, even before
// the application sends a page_view or purchase.
const container = `
  const layer = window.dataLayer
  const states = {}
  window.observedTagEvents = []
  function consume(command) {
    if (command[0] === 'consent') Object.assign(states, command[2])
    if (command.event) window.observedTagEvents.push({
      event: command.event, consent: { ...states }, ecommerce: command.ecommerce
    })
  }
  layer.forEach(consume)
  const push = layer.push.bind(layer)
  layer.push = (...commands) => { const length = push(...commands); commands.forEach(consume); return length }
`

async function fixture(browser) {
  const dist = path.resolve('dist')
  const template = await fs.readFile(path.join(dist, 'index.html'), 'utf8')
  assert(template.includes('<!--google-tag-->') && template.includes('data-analytics-measurement-id=""'))
  const html = template.replace('<!--google-tag-->', '<script src="/analytics/initialize.js"></script>')
    .replace('data-analytics-measurement-id=""', `data-analytics-measurement-id="${id}"`)
  const context = await browser.newContext({ locale: 'cs-CZ' })
  const page = await context.newPage()
  page.setDefaultTimeout(10000)
  await page.clock.setFixedTime(new Date('2026-11-21T12:00:00Z'))
  const errors = [], orders = [], loaders = []
  let releaseLoader
  const heldLoader = new Promise(resolve => { releaseLoader = resolve })
  page.on('pageerror', error => errors.push(error.message))
  const api = {
    '/api/settings': { google_analytics_measurement_id: id, delivery_fee_cents: 0, delivery_postal_codes: ['11000'], cash_on_delivery_enabled: true },
    '/api/products': [product],
    '/api/terms': { version: 1, title: 'Obchodní podmínky', content: 'Test', updated_at: '2026-11-21T12:00:00Z' },
    '/api/delivery-options': { dates: [{ value: '2026-11-23', label: 'Pondělí' }], slots: ['09:00–10:00'] },
    '/api/address-suggestions': [],
    '/api/auth/me': { error: 'Nepřihlášen' }
  }
  await context.route('**/*', async route => {
    const url = new URL(route.request().url())
    if (url.href === loader) {
      // The test releases or aborts the held request at an exact point in checkout.
      loaders.push(route)
      releaseLoader(route)
      return
    }
    if (url.origin === shopUrl) {
      if (url.pathname === '/') return route.fulfill({ contentType: 'text/html', body: html })
      if (Object.hasOwn(api, url.pathname)) return route.fulfill({ json: api[url.pathname], status: url.pathname === '/api/auth/me' ? 401 : 200 })
      if (url.pathname === '/api/orders' && route.request().method() === 'POST') {
        const requested = route.request().postDataJSON()
        orders.push(requested)
        return route.fulfill({ json: {
          ...requested, id: '6596e4c4-b351-4760-84bb-d0937bc80b66', number: orderNumber, status: 'new',
          payment_status: 'unpaid', subtotal_cents: 12000, delivery_fee_cents: 0, total_cents: 12000,
          items: [{ product_id: 1, quantity: 1, name: product.name, unit_price_cents: 12000, total_cents: 12000 }]
        } })
      }
      if (!url.pathname.startsWith('/api/')) {
        return route.fulfill({ path: path.join(dist, url.pathname) })
      }
    }
    errors.push('Unexpected request: ' + url.origin + url.pathname)
    return route.abort()
  })
  return { context, page, errors, orders, loaders, heldLoader }
}

async function order(shop) {
  const { page } = shop
  await page.locator('.product-card').first().getByRole('button', { name: /Přidat .* do košíku/ }).click()
  await page.locator('.header-cart').click()
  await page.getByRole('button', { name: 'Pokračovat k doručení', exact: true }).click()
  for (const [field, value] of Object.entries({
    name: 'Jana Testovací', tel: '+420 777 123 456', email: 'checkout@example.test',
    'street-address': 'Testovací 12', city: 'Praha', 'postal-code': '11000'
  })) await page.locator(`[name="${field}"]`).fill(value)
  await page.getByRole('button', { name: 'Zkontrolovat objednávku', exact: true }).click()
  await page.locator('[name=terms-accepted]').check()
  await page.getByRole('button', { name: /Objednat s povinností platby/ }).click()
  await page.getByRole('heading', { name: 'Objednávku jsme přijali.', exact: true }).waitFor()
  assert.equal(shop.orders.length, 1, 'Analytics availability must never delay or retry the order')
}

async function run(browser, scenario) {
  const shop = await fixture(browser)
  const { page, context, loaders } = shop
  const peerWithdrawal = scenario === 'withdrawn in another tab'
  try {
    await page.goto(shopUrl)
    await page.locator('.product-card').first().waitFor()
    assert.equal(loaders.length, 0)
    const request = page.waitForRequest(loader)
    await page.getByRole('button', { name: 'Povolit', exact: true }).click()
    await request
    const held = await shop.heldLoader
    assert.equal(loaders.length, 1)
    if (scenario === 'blocked') await held.abort('blockedbyclient')
    await order(shop)
    assert.deepEqual(await page.evaluate(() => window.dataLayer.filter(entry => entry.event === 'purchase')), [],
      'The purchase must wait for the loader')
    if (scenario === 'withdrawn' || peerWithdrawal) {
      await page.getByRole('button', { name: 'Zavřít košík', exact: true }).click()
      const chooser = peerWithdrawal ? await context.newPage() : page
      if (peerWithdrawal) {
        await chooser.route(loader, route => route.abort('blockedbyclient'))
        await chooser.goto(shopUrl)
      }
      await chooser.getByRole('button', { name: 'Nastavení cookies', exact: true }).click()
      await chooser.getByRole('button', { name: 'Odmítnout', exact: true }).click()
      if (peerWithdrawal) await chooser.close()
    }
    if (scenario !== 'blocked') {
      await held.fulfill({ contentType: 'application/javascript', body: container })
      await page.waitForFunction(() => Array.isArray(window.observedTagEvents))
      if (scenario === 'slow') {
        await page.waitForFunction(() => window.observedTagEvents.some(item => item.event === 'purchase'))
        const observed = await page.evaluate(() => window.observedTagEvents)
        assert.deepEqual(observed.map(item => item.event), ['gtm.js', 'brunch_analytics_ready', 'purchase'])
        assert.equal(observed[0].consent.analytics_storage, 'denied')
        assert.equal(observed[1].consent.analytics_storage, 'granted')
        assert.equal(observed[2].consent.analytics_storage, 'granted')
        assert(observed.every(item => item.consent.ad_storage === 'denied'))
        assert.equal(observed[2].ecommerce.transaction_id, orderNumber)
      } else {
        const observed = await page.evaluate(() => window.observedTagEvents)
        assert(observed.some(item => item.event === 'gtm.js'), 'The postponed script must actually execute in this fixture')
        for (const item of observed) {
          assert.notEqual(item.consent.analytics_storage, 'granted', 'A delayed container must not replay withdrawn consent on ' + item.event)
          assert(!['purchase', 'brunch_page_view'].includes(item.event))
        }
        await page.getByRole('button', { name: 'Nastavení cookies', exact: true }).click()
        await page.getByRole('button', { name: 'Povolit', exact: true }).click()
        await page.waitForFunction(() => window.observedTagEvents.some(item => item.event === 'brunch_page_view'))
        assert.equal(await page.evaluate(() => window.observedTagEvents.filter(item => item.event === 'purchase').length), 0,
          'Granting again must not resurrect the purchase discarded on withdrawal')
      }
    }
    assert.equal(loaders.length, 1)
    assert.deepEqual(shop.errors, [])
    console.log('Passed checkout with ' + scenario + ' GTM')
  } finally { await context.close() }
}

async function main() {
  const browser = await chromium.launch({ headless: true })
  try {
    for (const scenario of ['blocked', 'slow', 'withdrawn', 'withdrawn in another tab']) await run(browser, scenario)
  } finally { await browser.close() }
}

main().catch(error => { console.error(error); process.exitCode = 1 })
