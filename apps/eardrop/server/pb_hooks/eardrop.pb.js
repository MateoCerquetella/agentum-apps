/// <reference path="../pb_data/types.d.ts" />

// A personal server: the first sign-up makes the account, then sign-ups close.
// Your other computers sign in to that same account.
// With AGENTUM_URL set, the account is your Agentum one (below), so nobody signs up.
onRecordCreateRequest((e) => {
  if (!e.hasSuperuserAuth() && $os.getenv("AGENTUM_URL")) {
    throw new ForbiddenError("This server signs in with Agentum: use your Agentum username and password.");
  }
  if (!e.hasSuperuserAuth() && e.app.countRecords("users") > 0) {
    throw new ForbiddenError("This Eardrop server already has its account. Sign in with it instead.");
  }
  e.next();
}, "users");

// With AGENTUM_URL (the hub's address, e.g. http://192.168.88.250:7000), you sign in with your
// Agentum username and password, and the hub checks them. The Eardrop account is made on the first
// sign-in (email <username>@agentum.lan, which also works as the username) and takes the Agentum
// password, so changing it in Agentum signs your computers out of sync too.
onRecordAuthWithPasswordRequest((e) => {
  const hub = $os.getenv("AGENTUM_URL").replace(/\/+$/, "");
  if (!hub) return e.next();
  const user = e.identity.trim().toLowerCase().replace(/@agentum\.lan$/, "");
  const res = $http.send({
    url: hub + "/api/auth/login",
    method: "POST",
    body: JSON.stringify({ username: user, password: e.password }),
    headers: { "content-type": "application/json", "x-forwarded-for": e.realIP() },
    timeout: 15,
  });
  if (res.statusCode == 429) throw new TooManyRequestsError("Too many tries. Wait 5 minutes.");
  if (res.statusCode != 200) throw new BadRequestError("Wrong Agentum username or password.");
  // The check made a hub session; it isn't needed.
  const session = res.cookies["odysseus_session"];
  if (session) {
    try {
      $http.send({ url: hub + "/api/auth/logout", method: "POST", headers: { cookie: "odysseus_session=" + session.value }, timeout: 15 });
    } catch (_) {}
  }

  const email = user + "@agentum.lan";
  let record;
  try {
    record = e.app.findAuthRecordByEmail("users", email);
  } catch (_) {
    record = new Record(e.collection);
    record.setEmail(email);
    record.setVerified(true);
    record.set("name", user);
  }
  if (!record.validatePassword(e.password)) {
    record.setPassword(e.password);
    e.app.save(record);
  }
  e.record = record;
  e.next();
}, "users");

// A revocation's time comes from the server, not the device's clock.
onRecordCreate((e) => {
  e.record.set("at", Date.now());
  e.next();
}, "note_revocations");
