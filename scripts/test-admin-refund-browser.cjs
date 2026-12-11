// Exercise the real admin page with isolated order and payment fixtures.
const assert = require('node:assert/strict')
const path = require('node:path')
const { chromium } = require('playwright')

const origin = 'https://brunch.example.test'
const base = {
  version: 3, name: 'Test', email: 'test@example.test', city: 'Praha', street: 'Ulice 1',
  postal_code: '11000', delivery_date: '2026-11-23', delivery_slot: '08:00', items: [], history: [],
  payment_method: 'card', payment_status: 'paid', status: 'confirmed', created_at: '2026-11-21T10:00:00Z',
  total_cents: 5200, subtotal_cents: 5200, delivery_fee_cents: 0
}
const receipt = { amount_cents: 5200, currency: 'CZK', session_id: 'session', transaction_id: 'transaction', verified_at: base.created_at }
const paid = { state: 'paid', receipt }
const orders = [
  { id: 'online', online_payment: paid },
  { id: 'cash', payment_method: 'cash_on_delivery', status: 'delivered' },
  { id: 'terminal', payment_method: 'card_on_delivery', status: 'out_for_delivery' },
  { id: 'late', status: 'expired', payment_status: 'unpaid', online_payment: { state: 'review', receipt } },
  { id: 'unpaid', status: 'awaiting_payment', payment_status: 'unpaid' },
  { id: 'mismatch', status: 'expired', payment_status: 'unpaid', online_payment: { state: 'review', receipt: { ...receipt, amount_cents: 1 } } },
  { id: 'missing-receipt', online_payment: { state: 'paid' } },
  { id: 'staging', number: 'TEST-123', online_payment: paid },
  { id: 'refunded-offline', payment_status: 'refunded', payment_method: 'cash_on_delivery' }
].map(order => ({ ...base, number: `BR-${order.id}`, ...order }))

async function main() {
  const browser = await chromium.launch({ headless: true })
  const page = await browser.newPage({ locale: 'cs-CZ' })
  const errors = [], writes = [], prompts = []
  let accept = false
  page.on('pageerror', error => errors.push(error.message))
  page.on('dialog', async prompt => {
    prompts.push(prompt.message())
    if (accept) await prompt.accept()
    else await prompt.dismiss()
  })
  await page.route('**/*', async route => {
    const request = route.request(), url = new URL(request.url())
    const pathname = url.pathname, method = request.method()
    if (url.origin === origin) {
      if (!pathname.startsWith('/api/')) return route.fulfill({ path: path.join('public', pathname === '/admin/' ? '/admin/index.html' : pathname) })
      if (pathname === '/api/auth/me') return route.fulfill({ json: { user: { is_admin: true, email: 'admin@example.test' } } })
      if (pathname === '/api/admin/orders') return route.fulfill({ json: { orders, page: 1, total: orders.length } })
      for (const order of orders) {
        const detail = `/api/admin/orders/${order.id}`
        if (pathname === detail && method === 'GET') return route.fulfill({ json: order })
        if (pathname === detail + '/refund' && method === 'POST' || pathname === detail && method === 'PATCH') {
          const data = request.postDataJSON()
          writes.push([method, pathname, data])
          if (method === 'POST') order.payment_status = 'refunded'
          else order.status = data.status
          order.version++
          order.history = [...order.history, { status: order.status, payment_status: order.payment_status, created_at: base.created_at }]
          return route.fulfill({ json: order })
        }
      }
    }
    errors.push(`Unexpected request ${method} ${url}`)
    return route.abort()
  })
  const dialog = page.getByRole('dialog')
  const mark = dialog.getByRole('button', { name: 'Označit jako refundováno' })
  const row = id => page.getByRole('row').filter({ has: page.getByText(orders.find(o => o.id === id).number, { exact: true }) })
  async function open(id) {
    await row(id).getByRole('button', { name: 'Detail' }).click()
    await dialog.getByRole('heading', { name: 'Průběh objednávky' }).waitFor()
  }
  const close = () => dialog.getByRole('button', { name: 'Zavřít okno' }).click()
  const choices = field => field.locator('option').evaluateAll(options => options.map(o => o.value))
  try {
    await page.goto(origin + '/admin/')
    for (const id of ['unpaid', 'mismatch', 'missing-receipt', 'staging']) {
      await open(id)
      assert.equal(await mark.count(), 0, id)
      await close()
    }
    for (const id of ['cash', 'terminal', 'late']) {
      await open(id)
      assert(await mark.isVisible(), id)
      assert(!(await choices(dialog.getByLabel('Platba', { exact: true }))).includes('refunded'), 'Refunds require their own action')
      await close()
    }
    await open('online')
    await mark.click()
    assert.equal(writes.length, 0, 'Dismissing confirmation sends nothing')
    assert.match(prompts.at(-1), /již vrátili celou částku 52,00\s*Kč/)
    accept = true
    await mark.click()
    await dialog.locator('.history').getByText(/Potvrzená · Refundováno/).waitFor()
    assert.deepEqual(writes, [['POST', '/api/admin/orders/online/refund', { version: 3 }]])
    assert.equal(await mark.count(), 0)
    const status = dialog.getByLabel('Stav', { exact: true })
    assert.deepEqual(await choices(status), ['confirmed', 'cancelled'])
    assert(await dialog.getByLabel('Platba', { exact: true }).isDisabled())
    await close()
    await row('online').getByText('Refundováno', { exact: true }).waitFor()
    await row('online').getByRole('checkbox').check()
    assert.deepEqual(await choices(page.getByLabel('Nový stav', { exact: true })), ['cancelled'])
    await open('refunded-offline')
    await status.selectOption('cancelled')
    await dialog.getByRole('button', { name: 'Uložit změny' }).click()
    await dialog.locator('.history').getByText(/Zrušená · Refundováno/).waitFor()
    assert.deepEqual(writes.at(-1), ['PATCH', '/api/admin/orders/refunded-offline', { status: 'cancelled', payment_status: 'refunded', version: 3 }])
    await close()
    await open('late')
    await mark.click()
    await dialog.locator('.history').getByText(/Vypršela · Refundováno/).waitFor()
    assert.equal(await dialog.getByText(/Platba vyžaduje ruční kontrolu/).count(), 0)
    assert(await status.isDisabled())
    assert.deepEqual(errors, [])
    console.log('Passed: external refund confirmation, matching Teya receipt, test exclusion, offline payments, late payment, history, list and cancellation.')
  } finally { await browser.close() }
}
main().catch(error => { console.error(error); process.exitCode = 1 })
