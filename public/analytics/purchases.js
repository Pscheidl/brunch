// Remember only recent transaction numbers so reloading or retrying checkout
// does not report a second sale. GA4 also deduplicates by transaction_id.
const storageKey = 'brunch-measured-purchases-v1'

export function purchaseQueue() {
  const pending = new Map()
  const sent = new Set()

  function remembered() {
    try {
      const saved = JSON.parse(localStorage.getItem(storageKey))
      return Array.isArray(saved) ? saved : []
    } catch { return [] }
  }

  return {
    get pending() { return pending.size > 0 },
    add(purchase) {
      if (purchase?.transaction_id && purchase.items?.length) {
        pending.set(purchase.transaction_id, purchase)
      }
    },
    flush(send) {
      for (const [number, purchase] of pending) {
        const history = remembered()
        if (!sent.has(number) && !history.includes(number)) {
          send(purchase)
          sent.add(number)
          try { localStorage.setItem(storageKey, JSON.stringify([...history.slice(-99), number])) }
          catch { /* In-memory deduplication remains available. */ }
        }
        pending.delete(number)
      }
    },
    reset({ forgetHistory }) {
      pending.clear()
      if (!forgetHistory) return
      sent.clear()
      try { localStorage.removeItem(storageKey) } catch { /* Storage is disabled. */ }
    }
  }
}
