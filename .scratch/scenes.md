code ts
  const charges = store.once<Receipt>('charges', { keep: '1d' })

  app.post('/pay', async req => {
    const key = req.headers['idempotency-key']
    return charges.run(key, () => stripe.charge(req.body.order, key))
  })
end
actor buyer  "Buyer"       at 8,50  icon=app
actor one    "Request 1"   at 36,22 icon=server
actor two    "Request 2"   at 36,80 icon=server
actor kv     "kv.db"       at 64,50 icon=disk
actor stripe "Stripe"      at 92,50 icon=card
link buyer one
link buyer two
link one kv
link two kv
link one stripe
set kv "charges: —"
set stripe "charged: 0"

step "The buyer double-clicks “Pay”. Two requests with the same idempotency key reach your API at once." line=3-4
  send buyer -> one "POST /pay"
  & send buyer -> two "POST /pay"

step "Request 1 asks charges.run for the key. Nobody holds it, so it starts the charge." line=5
  send one -> kv "run key-7f"
  set kv "key-7f: running"
  send one -> stripe "charge $40"

step "Request 2 asks for the same key. It is already running, so Request 2 waits for that answer instead of charging again." line=5
  send two -> kv "run key-7f"
  say two "waiting…"

step "Stripe charges the card once. charges.run keeps the receipt under the key for a day." line=5
  set stripe "charged: 1"
  send stripe -> one "receipt" color=ok
  send one -> kv "keep receipt"
  set kv "key-7f: receipt"

step "Request 2 gets the same receipt. Both clicks are answered, and the card was charged once." line=5
  send kv -> two "receipt" color=ok
  send one -> buyer "200 receipt" color=ok
  & send two -> buyer "200 receipt" color=ok
  say stripe "1 charge" color=ok
---
code ts
  const emails = store.queue<Email>('emails', { timeout: '1m' })

  app.post('/signup', async req => {
    await emails.add({ to: req.body.email, kind: 'welcome' })
    return { ok: true }
  })

  emails.work(async email => {
    await mailer.send(email)
  })
end
actor user  "New user"  at 8,50  icon=app
actor api   "Your API"  at 30,50 icon=server
actor jobs  "jobs.db"   at 54,50 icon=disk
actor a     "Worker A"  at 76,20 icon=chip
actor b     "Worker B"  at 76,80 icon=chip
actor mail  "Mailer"    at 95,50 icon=mail
link user api
link api jobs
link jobs a
link jobs b
link a mail
link b mail
set jobs "emails: —"

step "Someone signs up. emails.add writes the job to jobs.db, and the API answers right away without waiting for the email." line=3-5
  send user -> api "POST /signup"
  send api -> jobs "add welcome"
  set jobs "emails: 1 waiting"
  send api -> user "200 ok" color=ok

step "Worker A takes the job. It has one minute, the queue's timeout, to finish it." line=8-9
  send jobs -> a "welcome · try 1"
  set jobs "emails: 1 running"

step "Worker A's process crashes before the email goes out. The job is still in jobs.db." line=9
  mark a down
  say a "crashed" color=bad

step "The minute passes with no answer, so jobs.db offers the job again." line=1
  wait 600
  set jobs "emails: 1 waiting · try 2"
  pulse jobs

step "Worker B takes it, sends the welcome email and marks the job done. Nothing was lost." line=8-9
  send jobs -> b "welcome · try 2"
  send b -> mail "welcome"
  say mail "sent" color=ok
  send b -> jobs "done" color=ok
  set jobs "emails: 0 waiting"
---
code ts
  const api = store.rateLimit('api', { rate: '1/s', burst: 3 })

  app.use(async req => {
    const { ok, retryAt } = await api.allow(req.userId)
    if (!ok) return tooManyRequests(retryAt)
  })
end
actor bot  "Bob's script" at 10,50 icon=app
actor api  "Your API"     at 46,50 icon=server
actor kv   "kv.db"        at 84,50 icon=disk
link bot api
link api kv
set kv "user 42: ● ● ●"

step "Bob's script calls your API four times in the same second. The limit allows 1 request a second, with a burst of 3." line=1
  pulse kv

step "Each request asks api.allow first. The first three each take one of the three slots." line=4
  send bot -> api "GET 1"
  send api -> kv "allow 42"
  set kv "user 42: ● ● ○"
  send bot -> api "GET 2"
  & send api -> kv "allow 42"
  set kv "user 42: ● ○ ○"
  send bot -> api "GET 3"
  & send api -> kv "allow 42"
  set kv "user 42: ○ ○ ○"

step "The fourth finds no slot. allow answers ok: false and when to try again, and your API returns 429." line=4-5
  send bot -> api "GET 4"
  send api -> kv "allow 42"
  send api -> bot "429 · retry in 1s" color=bad

step "A second later one slot is back, so the next request passes. Bob's script gets 1 request a second, never more." line=4
  wait 500
  set kv "user 42: ● ○ ○"
  send bot -> api "GET 5"
  send api -> kv "allow 42"
  set kv "user 42: ○ ○ ○"
  send api -> bot "200" color=ok
