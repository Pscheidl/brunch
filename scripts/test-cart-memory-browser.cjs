// Exercise the real WASM shop with local catalogue data and no external network.
const assert = require('node:assert/strict')
const path = require('node:path')
const { chromium } = require('playwright')

const origin = 'https://shop.example.test'
const dist = path.resolve('dist')
const choiceKey = 'brunch-remember-cart-until'
const basketKey = 'brunch-remembered-basket'
const product = {
  id: 4, name: 'Sendvičový box', variants: ['Šunka a sýr', 'Zeleninový'], category: 'Slané',
  description: 'Testovací svačina', tag: '', weight: '150 g', price_cents: 43000, ingredients: 'Pečivo',
  allergens: '1', image: '/images/brunch-spread.webp', active: true, stock: 10, version: 1
}

async function shop(browser, analyticsId = '') {
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, locale: 'cs-CZ' })
  const errors = []
  context.on('page', page => page.on('pageerror', error => errors.push(error.message)))
  const api = {
    '/api/products': [product],
    '/api/auth/me': { error: 'Nepřihlášen' },
    '/api/settings': { delivery_fee_cents: 4900, delivery_postal_codes: ['11000'], google_analytics_measurement_id: analyticsId },
    '/api/delivery-options': { dates: [], slots: [], postal_slots: {} },
    '/api/terms': { version: 1, title: 'Podmínky', content: 'Test', updated_at: '2026-11-21T12:00:00Z' }
  }
  await context.route('**/*', async route => {
    const url = new URL(route.request().url())
    if (url.origin === origin) {
      if (Object.hasOwn(api, url.pathname)) {
        return route.fulfill({ json: api[url.pathname], status: url.pathname === '/api/auth/me' ? 401 : 200 })
      }
      if (!url.pathname.startsWith('/api/')) {
        return route.fulfill({ path: path.join(dist, url.pathname === '/' ? 'index.html' : url.pathname) })
      }
    }
    errors.push(`Unexpected request ${url.origin}${url.pathname}`)
    return route.abort()
  })
  return { context, errors }
}

async function visit(context, now) {
  const page = await context.newPage()
  if (now) await page.clock.setFixedTime(now)
  await page.goto(origin)
  await page.locator('.product-card').waitFor()
  return page
}
const button = (scope, name) => scope.getByRole('button', { name, exact: true })
const memory = page => page.locator('[data-checkout-step=cart] .cart-memory')
const local = (page, key) => page.evaluate(key => localStorage.getItem(key), key)
const itemCount = page => page.locator('.header-cart .cart-count').innerText()
const openCart = page => page.locator('.header-cart').click()
async function addItem(page) {
  await button(page, 'Vybrat variantu: Sendvičový box').click()
  const detail = page.getByRole('dialog', { name: product.name, exact: true })
  await detail.getByRole('combobox').selectOption('Zeleninový')
  await button(detail, 'Přidat Sendvičový box do košíku').click()
  await button(detail, 'Zavřít detail svačiny').click()
}
async function assertEqualButtons(page, width) {
  await page.setViewportSize({ width, height: 844 })
  const [yes, no] = await Promise.all(['Přijmout', 'Odmítnout'].map(name => button(memory(page), name).boundingBox()))
  assert.ok(yes && no, `Both choices are visible at ${width}px`)
  assert.ok(Math.abs(yes.width - no.width) <= 1 && yes.height === no.height, `Equal choice sizes at ${width}px`)
  assert.ok(yes.height >= 44 && [yes, no].every(box => box.x >= 0 && box.x + box.width <= width), `Both fit and are tappable at ${width}px`)
}

async function main() {
  const browser = await chromium.launch({ headless: true })
  try {
    const { context, errors } = await shop(browser)
    const page = await visit(context)
    assert.equal(await memory(page).isVisible(), false)
    assert.equal(await page.locator('#analytics-consent').count(), 0)
    await openCart(page)
    assert.equal(await memory(page).isVisible(), false)
    await button(page, 'Zavřít košík').click()
    await addItem(page)
    assert.equal(await local(page, choiceKey), null)
    assert.equal(await local(page, basketKey), null)
    await openCart(page)
    for (const width of [320, 390, 1280]) await assertEqualButtons(page, width)
    await button(page, 'Pokračovat k doručení').click()
    await page.locator('.checkout-form').waitFor()
    assert.equal(await local(page, choiceKey), null, 'Checkout does not require the optional choice')
    await page.reload()
    await page.locator('.product-card').waitFor()
    assert.equal(await itemCount(page), '1', 'Ignoring still permits refresh in this tab')
    const emptyTab = await visit(context)
    assert.equal(await itemCount(emptyTab), '0', 'No consent means a fresh tab starts empty')
    await emptyTab.close()
    await openCart(page)
    if (!await memory(page).isVisible()) await page.locator('.checkout-stepper button').first().click()
    await button(memory(page), 'Odmítnout').click()
    await button(memory(page), 'Změnit volbu').waitFor()
    assert.equal(await local(page, basketKey), null)
    assert.equal(await itemCount(page), '1')
    await page.reload()
    await page.locator('.product-card').waitFor()
    await openCart(page)
    await button(memory(page), 'Změnit volbu').click()
    const beforeAccept = Date.now()
    await button(memory(page), 'Přijmout').click()
    const stored = JSON.parse(await local(page, basketKey))
    assert.deepEqual(stored.cart, { 4: 1 })
    assert.deepEqual(stored.variants, { 4: 'Zeleninový' })
    const week = 7 * 86400 * 1000
    assert.ok(stored.until >= beforeAccept + week && stored.until <= Date.now() + week)
    const restored = await visit(context)
    assert.equal(await itemCount(restored), '1')
    await openCart(restored)
    assert.equal(await restored.locator('.cart-dialog .variant-selector select').inputValue(), 'Zeleninový')
    await button(memory(restored), 'Změnit volbu').click()
    await button(memory(restored), 'Odmítnout').click()
    await button(memory(restored), 'Změnit volbu').waitFor()
    assert.equal(await itemCount(restored), '1', 'Withdrawal keeps the active purchase')
    assert.equal(await local(page, basketKey), null, 'Withdrawal deletes the remembered basket across tabs')
    const afterWithdrawal = await visit(context)
    assert.equal(await itemCount(afterWithdrawal), '0')
    await afterWithdrawal.close()
    await button(memory(restored), 'Změnit volbu').click()
    await button(memory(restored), 'Přijmout').click()
    await button(memory(restored), 'Změnit volbu').waitFor()
    await button(restored, 'Odebrat celou položku: Sendvičový box').click()
    assert.equal(await local(restored, basketKey), null)
    await page.reload()
    await page.locator('.product-card').waitFor()
    assert.equal(await itemCount(page), '0', 'A stale tab never resurrects an emptied basket after refresh')
    await addItem(page)
    assert.ok(await local(page, basketKey), 'The seven-day choice also applies to newly added items')
    const afterExpiry = await visit(context, new Date(Date.now() + week + 60000))
    assert.equal(await itemCount(afterExpiry), '0', 'Expired consent cannot restore a previous basket')
    assert.equal(await local(afterExpiry, basketKey), null)
    assert.deepEqual(errors, [])
    await context.close()

    const legacy = await shop(browser, 'G-TEST123456')
    const oldTab = await legacy.context.newPage()
    await oldTab.addInitScript(() => {
      localStorage.setItem('brunch-cart-v2', '{"4":2}')
      localStorage.setItem('brunch-variants', '{"4":"Šunka a sýr"}')
    })
    await oldTab.goto(origin)
    await oldTab.locator('.product-card').waitFor()
    assert.equal(await itemCount(oldTab), '2', 'An existing basket is retained in the current tab')
    for (const key of [basketKey, choiceKey, 'brunch-cart-v2', 'brunch-variants']) assert.equal(await local(oldTab, key), null)
    await button(oldTab.locator('#analytics-consent'), 'Odmítnout').click()
    await openCart(oldTab)
    await button(memory(oldTab), 'Přijmout').click()
    assert.deepEqual(JSON.parse(await local(oldTab, basketKey)).variants, { 4: 'Šunka a sýr' })
    assert.equal(await local(oldTab, 'brunch-analytics-consent'), 'denied', 'Cart consent is independent of analytics')
    assert.deepEqual(legacy.errors, [])
    await legacy.context.close()

    const fullStorage = await shop(browser)
    await fullStorage.context.addInitScript(key => {
      const set = Storage.prototype.setItem
      Storage.prototype.setItem = function (name, value) {
        if (this === localStorage && name === key) throw new DOMException('Storage full', 'QuotaExceededError')
        return set.call(this, name, value)
      }
    }, basketKey)
    const limited = await visit(fullStorage.context)
    await addItem(limited)
    await openCart(limited)
    await button(memory(limited), 'Přijmout').click()
    assert.equal(await local(limited, choiceKey), null, 'A failed basket write must also clear the grant')
    assert.equal(await local(limited, basketKey), null)
    await button(limited, 'Pokračovat k doručení').click()
    await limited.locator('.checkout-form').waitFor()
    assert.equal(await itemCount(limited), '1', 'A full localStorage does not prevent the order')
    assert.deepEqual(fullStorage.errors, [])
    console.log('Passed: optional cart consent, equal button sizes, decline, accept, expiry, withdrawal, variants, migration, refresh, new tabs and independent analytics.')
  } finally { await browser.close() }
}
main().catch(error => { console.error(error); process.exitCode = 1 })
