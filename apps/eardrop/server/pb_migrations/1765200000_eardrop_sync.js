/// <reference path="../pb_data/types.d.ts" />

// Eardrop's sync server: every collection the app's cloud sync reads and writes
// (crates/cloud-sync, src/commands/cloud.rs). Rebuilt from the client, because
// the original server lived in a private repo. See ../README.md.
//
// Everything a member syncs is keyed on (client_id, workspace): `client_id` is
// the app's own UUID, `client_updated_at` its last-write-wins clock, `deleted`
// a tombstone, and `updated` (autodate) the cursor every pull pages by.

const MEMBER = "@request.auth.id != '' && workspace.members.id ?= @request.auth.id";
// Members read a note unless it's private to someone else (#191, #232).
const NOTE_READ = `${MEMBER} && (private = false || owner = @request.auth.id || shared_with ~ @request.auth.id)`;
// Viewers read but don't write.
const WRITER = `${MEMBER} && workspace.viewers.id ?!= @request.auth.id`;

const BIG_TEXT = 20000000; // characters: a text field's 0 means 5,000
const BIG_FILE = 2147483648; // bytes: a file field's 0 means 5 MB

function stamps() {
  return [
    { name: "created", type: "autodate", onCreate: true, onUpdate: false },
    { name: "updated", type: "autodate", onCreate: true, onUpdate: true },
  ];
}

function synced(name, workspaces, fields, extra) {
  return new Collection(Object.assign({
    type: "base",
    name,
    listRule: MEMBER,
    viewRule: MEMBER,
    createRule: WRITER,
    updateRule: WRITER,
    deleteRule: null, // deletes are tombstones (deleted = true), never hard
    fields: [
      { name: "client_id", type: "text", required: true, max: 100 },
      { name: "workspace", type: "relation", required: true, maxSelect: 1, collectionId: workspaces.id, cascadeDelete: true },
      ...fields,
      { name: "client_updated_at", type: "number", onlyInt: true },
      { name: "deleted", type: "bool" },
      ...stamps(),
    ],
    indexes: [
      `CREATE UNIQUE INDEX idx_${name}_client ON ${name} (client_id, workspace)`,
      `CREATE INDEX idx_${name}_pull ON ${name} (workspace, updated, id)`,
    ],
  }, extra || {}));
}

migrate((app) => {
  const users = app.findCollectionByNameOrId("users");

  const workspaces = new Collection({
    type: "base",
    name: "workspaces",
    listRule: "@request.auth.id != '' && members.id ?= @request.auth.id",
    viewRule: "@request.auth.id != '' && members.id ?= @request.auth.id",
    createRule: "@request.auth.id != '' && owner = @request.auth.id",
    updateRule: "@request.auth.id != '' && (owner = @request.auth.id || admins.id ?= @request.auth.id)",
    deleteRule: "@request.auth.id != '' && owner = @request.auth.id",
    fields: [
      { name: "name", type: "text", required: true, max: 200 },
      { name: "owner", type: "relation", required: true, maxSelect: 1, collectionId: users.id, cascadeDelete: false },
      { name: "members", type: "relation", maxSelect: 999, collectionId: users.id, cascadeDelete: false },
      { name: "admins", type: "relation", maxSelect: 999, collectionId: users.id, cascadeDelete: false },
      { name: "viewers", type: "relation", maxSelect: 999, collectionId: users.id, cascadeDelete: false },
      { name: "require_2fa", type: "bool" },
      ...stamps(),
    ],
  });
  app.save(workspaces);

  // Members see each other's name and email (the workspace's member list).
  users.listRule = "id = @request.auth.id || workspaces_via_members.members.id ?= @request.auth.id";
  users.viewRule = users.listRule;
  app.save(users);

  const notes = synced("notes", workspaces, [
    { name: "owner", type: "text", max: 100 },
    { name: "title", type: "text", max: 2000 },
    { name: "body", type: "text", max: BIG_TEXT },
    { name: "transcript", type: "text", max: BIG_TEXT },
    { name: "summary", type: "text", max: BIG_TEXT },
    { name: "language", type: "text", max: 40 },
    { name: "summary_preset", type: "text", max: 200 },
    { name: "folder_client_id", type: "text", max: 100 },
    { name: "client_client_id", type: "text", max: 100 },
    { name: "expected_speakers", type: "number", onlyInt: true },
    { name: "private", type: "bool" },
    { name: "shared_with", type: "json", maxSize: 100000 },
    { name: "created_at", type: "number", onlyInt: true },
    // The mix of a note from before takes (newer notes keep audio per take).
    { name: "audio", type: "file", maxSelect: 1, maxSize: BIG_FILE, protected: true },
  ], { listRule: NOTE_READ, viewRule: NOTE_READ });
  app.save(notes);

  app.save(synced("folders", workspaces, [{ name: "name", type: "text", max: 500 }]));
  app.save(synced("clients", workspaces, [{ name: "name", type: "text", max: 500 }]));
  app.save(synced("summary_prompts", workspaces, [
    { name: "name", type: "text", max: 500 },
    { name: "content", type: "text", max: 200000 },
  ]));

  // One recording take of a note, with its files. Protected: downloads need a
  // file token (POST /api/files/token), which the app mints per pull.
  const file = (name) => ({ name, type: "file", maxSelect: 1, maxSize: BIG_FILE, protected: true });
  app.save(synced("note_sessions", workspaces, [
    { name: "note", type: "relation", required: true, maxSelect: 1, collectionId: notes.id, cascadeDelete: true },
    { name: "session_index", type: "number", onlyInt: true },
    { name: "started_at", type: "number", onlyInt: true },
    { name: "duration_ms", type: "number", onlyInt: true },
    { name: "streams", type: "json", maxSize: 10000 },
    file("playback"), file("mic"), file("sys"), file("timeline"), file("chunks"),
  ]));

  // Someone lost access to a private note (#232). `at` is stamped by the server
  // (pb_hooks/eardrop.pb.js).
  app.save(new Collection({
    type: "base",
    name: "note_revocations",
    listRule: MEMBER,
    viewRule: MEMBER,
    createRule: MEMBER,
    updateRule: null,
    deleteRule: null,
    fields: [
      { name: "note_client_id", type: "text", required: true, max: 100 },
      { name: "workspace", type: "relation", required: true, maxSelect: 1, collectionId: workspaces.id, cascadeDelete: true },
      { name: "at", type: "number", onlyInt: true },
      ...stamps(),
    ],
    indexes: ["CREATE INDEX idx_note_revocations_pull ON note_revocations (workspace, updated, id)"],
  }));

  // The recording lock (docs/cloud/note-locks.md).
  app.save(new Collection({
    type: "base",
    name: "note_locks",
    listRule: MEMBER,
    viewRule: MEMBER,
    createRule: `${MEMBER} && holder = @request.auth.id`,
    updateRule: "@request.auth.id != '' && holder = @request.auth.id",
    deleteRule: "@request.auth.id != '' && (holder = @request.auth.id || expires < @now)",
    fields: [
      { name: "note", type: "text", required: true, max: 60 },
      { name: "workspace", type: "relation", required: true, maxSelect: 1, collectionId: workspaces.id, cascadeDelete: true },
      { name: "holder", type: "relation", required: true, maxSelect: 1, collectionId: users.id, cascadeDelete: true },
      { name: "holder_name", type: "text", max: 200 },
      { name: "expires", type: "date", required: true },
      ...stamps(),
    ],
    indexes: ["CREATE UNIQUE INDEX idx_note_locks_note ON note_locks (note)"],
  }));
}, (app) => {
  for (const name of ["note_locks", "note_revocations", "note_sessions", "summary_prompts", "clients", "folders", "notes", "workspaces"]) {
    app.delete(app.findCollectionByNameOrId(name));
  }
});
