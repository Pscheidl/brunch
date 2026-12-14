// Playwright serves local admin files and intercepts every HTTP request.
const assert = require('node:assert/strict')
const path = require('node:path')
const { chromium } = require('playwright')

async function main() {
  const browser = await chromium.launch({ headless: true, args: ['--no-sandbox'] })
  try {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 }, locale: 'cs-CZ', timezoneId: 'America/Los_Angeles' })
    await page.clock.setFixedTime(new Date('2027-03-26T23:30:00Z'))
    const root = path.resolve('public')
    const endpoint = '/api/admin/blocked-dates'
    const first = '2027-03-29'
    const second = '2027-03-30'
    const order = { id: 'b6f3a5ab-cce0-4dd7-b72a-e35de5bfea82', number: 'OBJ-2027-42', refund_required: true }
    const blocked = new Map()
    const writes = []
    const errors = []
    let failNext = ''
    page.on('pageerror', error => errors.push(error.message))
    await page.route('**/*', async route => {
      const url = new URL(route.request().url())
      assert.equal(url.origin, 'http://brunch.test')
      const method = route.request().method()
      const reply = json => route.fulfill({ json })
      if (!url.pathname.startsWith('/api/')) {
        const name = url.pathname.endsWith('/') ? url.pathname + 'index.html' : url.pathname
        const file = path.resolve(root, '.' + name)
        assert.ok(file.startsWith(root + path.sep))
        return route.fulfill({ path: file })
      }
      if (url.pathname === '/api/auth/me') return reply({ user: { is_admin: true, email: 'admin@example.test' } })
      if (url.pathname === '/api/admin/settings') return reply({ delivery_fee_cents: 0, order_email: 'orders@example.test', version: 1 })
      if (url.pathname === '/api/admin/pickup-settings') return reply({ enabled: false, slots: [] })
      if (url.pathname.startsWith(endpoint) && method === failNext) {
        failNext = ''
        return route.fulfill({ status: 503, json: { error: 'Dočasně nedostupné ' + method } })
      }
      if (url.pathname === endpoint && method === 'GET') return reply({ days: [...blocked.values()] })
      if (url.pathname === endpoint && method === 'POST') {
        const payload = route.request().postDataJSON()
        writes.push(payload)
        const days = [first, second].filter(date => date >= payload.start_date && date <= payload.end_date)
        for (const date of days) blocked.set(date, { date, cancelled_orders: date === first ? [order] : [] })
        return reply({ days: days.map(date => blocked.get(date)) })
      }
      if (url.pathname === endpoint + '/' + first && method === 'DELETE') {
        blocked.delete(first)
        return route.fulfill({ status: 204 })
      }
      if (url.pathname === '/api/admin/orders/' + order.id) return reply({
        ...order, version: 2, name: 'Test', email: 'test@example.test', created_at: '2027-03-25T10:00:00Z',
        delivery_date: first, delivery_slot: '08:00–09:00', items: [],
        subtotal_cents: 10000, delivery_fee_cents: 0, total_cents: 10000,
        status: 'cancelled', payment_status: 'paid', payment_method: 'card',
        online_payment: { state: 'paid', receipt: { amount_cents: 10000, currency: 'CZK' } }
      })
      errors.push(method + ' ' + url.pathname)
      return route.abort()
    })
    await page.goto('http://brunch.test/admin/#settings')
    const panel = page.locator('.blocked-dates')
    const open = () => panel.locator('summary').click()
    await open()
    await panel.getByText('Žádné blokované termíny.').waitFor()
    const start = panel.getByLabel('Od data', { exact: true })
    const end = panel.getByLabel('Do data', { exact: true })
    const block = panel.getByRole('button', { name: 'Zablokovat termín', exact: true })
    assert.equal(await start.getAttribute('min'), '2027-03-27')
    await start.fill(first)
    await end.fill('2028-04-01')
    await block.click()
    assert.equal(await end.evaluate(input => input.validity.rangeOverflow), true)
    assert.equal(writes.length, 0)
    await end.fill(second)
    page.once('dialog', async prompt => {
      assert.match(prompt.message(), /zrušit všechny dosud nevyřízené objednávky/)
      await prompt.dismiss()
    })
    await block.click()
    assert.equal(writes.length, 0)
    failNext = 'POST'
    page.once('dialog', prompt => prompt.accept())
    await block.click()
    await panel.getByRole('alert').getByText('Dočasně nedostupné POST').waitFor()
    await panel.getByText('Žádné blokované termíny.').waitFor()
    assert.equal(await start.inputValue(), first)
    assert.equal(await end.inputValue(), second)
    failNext = 'GET'
    page.once('dialog', prompt => prompt.accept())
    await block.click()
    await panel.getByRole('alert').getByText('Dočasně nedostupné GET').waitFor()
    assert.equal(await panel.getByText('Žádné blokované termíny.').count(), 0)
    await panel.getByRole('button', { name: 'Obnovit seznam' }).click()
    await panel.getByText('Je třeba vrátit platbu').waitFor()
    assert.deepEqual(writes, [{ start_date: first, end_date: second }])
    const dates = panel.locator('.blocked-days > li')
    assert.equal(await dates.count(), 2)
    await panel.getByRole('button', { name: order.number }).click()
    const detail = page.getByRole('dialog')
    await detail.getByRole('heading', { name: order.number }).waitFor()
    await detail.getByRole('button', { name: 'Označit jako refundováno' }).waitFor()
    await detail.getByRole('button', { name: 'Zavřít okno' }).click()
    await start.fill(second)
    page.once('dialog', prompt => prompt.accept())
    await block.click()
    await page.waitForFunction(() => !document.querySelector('.blocked-controls').disabled)
    assert.deepEqual(writes[1], { start_date: second, end_date: second })
    assert.equal(await dates.count(), 2)
    failNext = 'DELETE'
    await dates.first().getByRole('button', { name: /Uvolnit den/ }).click()
    await panel.getByRole('alert').getByText('Dočasně nedostupné DELETE').waitFor()
    await panel.getByText('Je třeba vrátit platbu').waitFor()
    await dates.first().getByRole('button', { name: /Uvolnit den/ }).click()
    await panel.getByRole('button', { name: order.number }).waitFor({ state: 'hidden' })
    assert.equal(await dates.count(), 1)
    assert.equal(await dates.locator('time').getAttribute('datetime'), second)
    await page.reload()
    await open()
    await dates.locator('time').waitFor()
    assert.equal(await dates.locator('time').getAttribute('datetime'), second)
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true)
    assert.deepEqual(errors, [])
    console.log('Blocked dates, cancellation results, refund detail, overlap, single-day release and reload passed.')
  } finally { await browser.close() }
}
main().catch(error => { console.error(error); process.exitCode = 1 })
