// Real checkout on a disposable, demo-seeded local database with an active delivery area.
// Only the Google scripts, collection endpoints and external address lookup are simulated.
const assert = require('node:assert/strict')
const { randomUUID } = require('node:crypto')
const { chromium } = require('playwright')
const { adminTestPassword, loginAdministrator } = require('./admin-test-login.cjs')
const { base, collect, containerId, fixture, id, idle, saveId } = require('./test-analytics-browser.cjs')

async function adminOrder(admin, orderId) {
  const response = await admin.request.get(base + '/api/admin/orders/' + orderId)
  assert.equal(response.status(), 200, await response.text())
  return response.json()
}

async function checkout(shop, admin, settings, scenario, created) {
  const { page } = shop
  await page.goto(base)
  const cards = page.locator('.product-card')
  for (const index of [0, 1]) await cards.nth(index).getByRole('button', { name: /Přidat .* do košíku/ }).click()
  await page.locator('.header-cart').click()
  await page.getByRole('button', { name: 'Pokračovat k doručení', exact: true }).click()
  const email = 'analytics-' + randomUUID() + '@example.test'
  const inputs = {
    email, name: 'Žofie Analytická', tel: '+420 777 123 864', 'street-address': 'Testovací 123',
    city: 'Město testování', 'postal-code': settings.delivery_postal_codes[0], notes: 'Soukromá poznámka k měření'
  }
  for (const [field, value] of Object.entries(inputs)) await page.locator('[name="' + field + '"]').fill(value)
  await page.getByRole('button', { name: 'Zkontrolovat objednávku', exact: true }).click()
  await page.locator('[name=terms-accepted]').check()
  await page.locator('[name=payment-method][value=' + scenario.payment + ']').check()

  const before = shop.purchases.length
  const submit = page.getByRole('button', { name: /Objednat s povinností platby/ })
  const orders = base + '/api/orders'
  let lost
  if (scenario.retry) {
    // Let PostgreSQL commit, then drop the response before the storefront gets it.
    await page.route(orders, async route => {
      const response = await route.fetch()
      if (!response.ok()) return route.fulfill({ response })
      const order = await response.json()
      lost = { order, key: route.request().postDataJSON().idempotency_key }
      created.add(order.id)
      await route.abort('failed')
    }, { times: 1 })
    await submit.click()
    await page.locator('[data-checkout-step=payment] .api-message.error').waitFor()
    assert(lost)
    assert.equal((await adminOrder(admin, lost.order.id)).number, lost.order.number)
    assert.equal(shop.purchases.length, before, 'A lost response must not trigger a sale in the browser')
  }
  const committed = page.waitForResponse(r => r.request().method() === 'POST' && new URL(r.url()).pathname === '/api/orders')
  await submit.click()
  const response = await committed
  assert.equal(response.status(), 200, await response.text())
  const accepted = await response.json()
  created.add(accepted.id)
  const request = response.request().postDataJSON()
  if (lost) {
    assert.equal(accepted.id, lost.order.id)
    assert.equal(request.idempotency_key, lost.key)
  }
  await page.getByRole('heading', { name: 'Objednávku jsme přijali.', exact: true }).waitFor()
  await idle(page)
  const stored = await adminOrder(admin, accepted.id)
  assert.equal(stored.payment_method, scenario.payment)
  assert.equal(stored.status, 'new')
  assert.equal(stored.payment_status, 'unpaid')
  assert.equal(stored.email, email)
  assert.equal(stored.number, accepted.number)
  assert.equal(stored.items.length, 2)
  assert(stored.delivery_fee_cents > 0, 'Use a test delivery fee above zero to distinguish shipping from merchandise')
  assert.equal(stored.total_cents, stored.subtotal_cents + stored.delivery_fee_cents)
  const matches = await admin.request.get(base + '/api/admin/orders', { params: { q: email } })
  assert.equal(matches.status(), 200)
  assert.equal((await matches.json()).total, 1, 'One checkout must create one database order, including after a retry')

  if (scenario.consent) {
    assert.equal(shop.purchases.length, before + 1)
    const expected = {
      transaction_id: stored.number, currency: 'CZK', value: stored.subtotal_cents / 100, shipping: stored.delivery_fee_cents / 100,
      items: stored.items.map(line => ({
        item_id: String(line.product_id), item_name: line.name, quantity: line.quantity, price: line.unit_price_cents / 100,
        ...(line.variant ? { item_variant: line.variant } : {})
      }))
    }
    const common = { page_location: base + '/', page_title: 'Brunch Éra', page_referrer: '' }
    assert.deepEqual(shop.purchases.at(-1), scenario.tag === containerId
      ? { event: 'purchase', ...common, ecommerce: expected }
      : { send_to: id, ...common, ...expected })
  } else {
    assert.equal(shop.purchases.length, before, 'A real accepted order without consent must remain unmeasured')
  }
  const transmitted = JSON.stringify([shop.google, shop.views, shop.purchases])
  for (const value of [email, inputs.name, inputs.tel, inputs['street-address'], inputs.city, inputs.notes, stored.id, request.idempotency_key]) {
    assert(!transmitted.includes(value), 'Private checkout data reached Google')
  }
  await page.reload()
  await idle(page)
  assert.equal(shop.purchases.length, before + Number(scenario.consent), 'Reloading checkout must not count the order again')
}

async function checkCheckoutHandoffs(browser, admin, settings) {
  const address = {
    label: 'Soukromá kancelář', name: 'Alena Příkladová', street: 'Adresa příjemce 53', city: 'Město testování',
    postal_code: settings.delivery_postal_codes[0], phone: '+420777123864', notes: 'Soukromý pokyn pro předání'
  }
  const team = { id: randomUUID(), name: 'Soukromý tým', closed_at: new Date().toISOString(), deadline: new Date().toISOString(), invite_token: randomUUID() }
  const teamNotes = 'Soukromé rozdělení svačin pro tým'
  const product = (await (await admin.request.get(base + '/api/products')).json())[0]
  for (const kind of ['address', 'team']) {
    const shop = await fixture(browser, 1280)
    const { page } = shop
    try {
      await shop.context.addCookies(await admin.context().cookies(base))
      await page.goto(base)
      await page.getByRole('button', { name: 'Povolit', exact: true }).click()
      await idle(page)
      const cartCount = kind === 'address' ? 1 : 2
      if (kind === 'address') {
        const card = page.locator('.product-card').filter({ has: page.locator('a[href="/?product=' + product.id + '"]') })
        await card.getByRole('button', { name: /Přidat .* do košíku/ }).click()
        await page.route(base + '/api/customer/addresses', route => route.fulfill({ json: [address] }))
        await page.goto(base + '/customer/#addresses')
      } else {
        const items = [{ product_id: product.id, quantity: cartCount }]
        const entries = {
          ['/api/team-orders']: [team],
          ['/api/team-orders/' + team.id]: { team, contributions: [], products: [product] },
          ['/api/team-orders/' + team.id + '/export']: { team_id: team.id, revision: 1, items, notes: teamNotes }
        }
        for (const [path, json] of Object.entries(entries)) await page.route(base + path, route => route.fulfill({ json }))
        await page.goto(base + '/team/#team=' + team.id)
      }

      const before = shop.views.length
      const googleRequests = shop.google.length
      await page.getByRole('button', { name: kind === 'address' ? 'Použít pro nákup' : 'Přenést do objednávky', exact: true }).click()
      await page.waitForURL(base + '/')
      const dialog = page.locator('dialog.cart-dialog[open]')
      await dialog.locator('.cart-item').getByText(product.name, { exact: true }).waitFor()
      assert.equal(await page.locator('.header-cart .cart-count').innerText(), String(cartCount))
      await dialog.getByRole('button', { name: 'Pokračovat k doručení', exact: true }).click()
      const notes = dialog.locator('[name=notes]')
      await notes.waitFor()
      assert.equal(await notes.inputValue(), kind === 'address' ? address.notes : teamNotes)
      if (kind === 'address') {
        assert.equal(await dialog.locator('[name=street-address]').inputValue(), address.street)
        assert.equal(await dialog.locator('[name=tel]').inputValue(), address.phone)
      }
      await idle(page)
      assert.equal(shop.views.length, before, 'Restoring a private checkout must not count as a catalog view')
      assert.equal(shop.google.length, googleRequests, 'No GTM request while entering checkout')
      assert.equal(shop.purchases.length, 0)
      const catalogView = page.waitForResponse(r => r.url() === collect && r.request().postDataJSON().event === 'page_view')
      await dialog.getByRole('button', { name: 'Zavřít košík', exact: true }).click()
      await catalogView
      await idle(page)
      assert.equal(shop.views.length, before + 1, 'Closing checkout should measure the catalog once')
      assert.equal(shop.views.at(-1).page_location, base + '/')
      assert.equal(shop.views.at(-1).page_referrer, '')
      const traffic = JSON.stringify([shop.views, shop.google])
      for (const value of [address.name, address.street, address.phone, address.notes, team.id, teamNotes, team.invite_token]) {
        assert(!traffic.includes(value), 'A checkout handoff exposed private data')
      }
      assert.deepEqual(shop.unexpected, [])
    } finally { await shop.context.close() }
  }
}

async function main() {
  const browser = await chromium.launch({ headless: true })
  const admin = await browser.newPage()
  const created = new Set()
  let original
  try {
    await loginAdministrator(admin, base, process.env.TEST_ADMIN_EMAIL || 'admin@example.test', adminTestPassword())
    await admin.getByRole('link', { name: 'Obecné nastavení webu' }).click()
    original = await admin.locator('[name=google_analytics_measurement_id]').inputValue()
    const shop = await fixture(browser, 1280)
    await shop.page.route(base + '/api/address-suggestions', route => route.fulfill({ json: [] }))
    const settings = await (await shop.page.request.get(base + '/api/settings')).json()
    assert(settings.delivery_postal_codes.length && settings.card_on_delivery_enabled && settings.cash_on_delivery_enabled,
      'Enable a delivery area and both pay-on-receipt methods in the local test database')
    const scenarios = [
      { tag: id, payment: 'cash_on_delivery', consent: true },
      { tag: containerId, payment: 'card_on_delivery', consent: true, retry: true },
      { tag: containerId, payment: 'cash_on_delivery', consent: false }
    ]
    for (const scenario of scenarios) {
      if (await admin.locator('[name=google_analytics_measurement_id]').inputValue() !== scenario.tag) await saveId(admin, scenario.tag)
      await shop.page.goto(base)
      if (!await shop.page.getByRole('button', { name: 'Povolit', exact: true }).isVisible()) {
        await shop.page.getByRole('button', { name: 'Nastavení cookies', exact: true }).click()
      }
      await shop.page.getByRole('button', { name: scenario.consent ? 'Povolit' : 'Odmítnout', exact: true }).click()
      await checkout(shop, admin, settings, scenario, created)
      if (scenario.retry) await checkCheckoutHandoffs(browser, admin, settings)
    }
    assert.equal(created.size, scenarios.length)
    assert.equal(new Set(shop.purchases.map(data => (data.ecommerce || data).transaction_id)).size, 2)
    assert.equal(shop.google.filter(request => request.url === collect).length, shop.views.length + shop.purchases.length)
    assert.deepEqual(shop.unexpected, [])
    console.log('Passed three database-backed orders, GA4 and GTM purchases, retry, denied consent and two private checkout handoffs.')
  } finally {
    try {
      for (const orderId of created) {
        const order = await adminOrder(admin, orderId)
        const cancelled = await admin.request.patch(base + '/api/admin/orders/' + orderId, {
          headers: { 'X-Brunch-Request': '1' }, data: { status: 'cancelled', payment_status: 'unpaid', version: order.version }
        })
        assert.equal(cancelled.status(), 200, await cancelled.text())
      }
    } finally {
      try {
        if (original !== undefined) {
          await admin.reload()
          await saveId(admin, original)
        }
      } finally { await browser.close() }
    }
  }
}

main().catch(error => { console.error(error); process.exitCode = 1 })
