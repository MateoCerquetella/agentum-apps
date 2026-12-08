/// <reference path="../pb_data/types.d.ts" />

// A personal server: the first sign-up makes the account, then sign-ups close.
// Your other computers sign in to that same account.
onRecordCreateRequest((e) => {
  if (!e.hasSuperuserAuth() && e.app.countRecords("users") > 0) {
    throw new ForbiddenError("This Eardrop server already has its account. Sign in with it instead.");
  }
  e.next();
}, "users");

// A revocation's time comes from the server, not the device's clock.
onRecordCreate((e) => {
  e.record.set("at", Date.now());
  e.next();
}, "note_revocations");
