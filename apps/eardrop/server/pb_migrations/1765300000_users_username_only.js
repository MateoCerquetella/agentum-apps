/// <reference path="../pb_data/types.d.ts" />

// Accounts are Agentum usernames (pb_hooks): no email.
migrate((app) => {
  const users = app.findCollectionByNameOrId("users");
  users.fields.getByName("email").required = false;
  app.save(users);
}, (app) => {
  const users = app.findCollectionByNameOrId("users");
  users.fields.getByName("email").required = true;
  app.save(users);
});
