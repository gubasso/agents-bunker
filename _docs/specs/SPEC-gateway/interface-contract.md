# Gateway interface contract

The public interface of `SPEC-gateway.md`.

## File formats

### A rule of a service file

- Encoding and syntax: one table of the TOML list `rules`
- Rule: `gateway:unmatched-request-is-refused`

| Field               | Type             | Required | Meaning                                                                                                                                                                                                                                                              |
| ------------------- | ---------------- | -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `action`            | string           | yes      | The action that decides the request, or `never` for a request that no setting allows                                                                                                                                                                                 |
| `methods`           | list of strings  | yes      | HTTP methods, or `["*"]`                                                                                                                                                                                                                                             |
| `path`              | string           | yes      | A path pattern. `*` is one segment, `**` is any run of characters, and `{project}` is the project of the request. `{project}` and `{id}` can be a part of a segment, such as `{project}-*`. `{id}` is an id of the service that `project.lookup` turns into the name |
| `query`             | table of strings | no       | Query pairs that the request must hold                                                                                                                                                                                                                               |
| `headers`           | table of strings | no       | Header values that the request must hold                                                                                                                                                                                                                             |
| `body`              | list of strings  | no       | Words, one of which the decoded body must hold. An escape form of JSON counts as the character                                                                                                                                                                       |
| `graphql.queries`   | boolean          | no       | The rule matches each GraphQL query                                                                                                                                                                                                                                  |
| `graphql.mutations` | list of strings  | no       | The rule matches each of these GraphQL mutations                                                                                                                                                                                                                     |
| `project.field`     | string           | no       | The field of the body that holds the project, such as `fields.project.key`                                                                                                                                                                                           |
| `project.id_field`  | string           | no       | The field of the body that holds an id of the service                                                                                                                                                                                                                |
| `project.lookup`    | table            | no       | `{ method, path, body, field }`, the read that turns the id into the name, where `{id}` stands for the id in `path` and `body`. Required with `id_field` and with `{id}` in the path                                                                                 |
| `reason`            | string           | yes      | Why the rule exists, for a refusal and for `service list`                                                                                                                                                                                                            |
| `source`            | string           | no       | The address of the documentation behind the rule                                                                                                                                                                                                                     |

A pattern that ends in `/**` also matches the path without that end. A request takes the action of each rule that matches it, and passes only when each of those actions is allowed.

## Machine output

### A refusal to an API request

- Stream: the body of the HTTP answer, `Content-Type: application/json`
- Format: one JSON object
- Rule: `gateway:refusal-has-the-form-of-the-client`

```json
{ "message": "agents-bunker: the gateway refused this request, not github: a release is the user's (services.github.allow.releases). To look it up, run agents-bunker service explain POST https://github.com/acme/foo/releases" }
```

### A refusal to a git request, or on a service with no git side

- Stream: the body of the HTTP answer, `Content-Type: text/plain; charset=utf-8`
- Format: one line, with the text of the field `message` above
- Rule: `gateway:refusal-has-the-form-of-the-client`

### `GET /__agents_bunker_probe`

- Stream: the HTTP answer
- Format: status 403 with a refusal as above. A storage service answers 401 to a request with no login
- Rule: `gateway:gateway-answers-its-own-probe`

### `POST /__agents_bunker_probe`

- Stream: the body of the HTTP answer, status 200
- Format: the request is one JSON object with `method`, `path`, and `body`. The answer has the fields of `service explain --json`
- Rule: `gateway:probe-tells-a-decision`

## Error codes

| Code  | Stream      | Exit code | Condition                                                                             | Rule                                       |
| ----- | ----------- | --------- | ------------------------------------------------------------------------------------- | ------------------------------------------ |
| `400` | HTTP status | none      | The request is not valid HTTP. The answer can be `403` too                            | `gateway:ambiguous-request-is-refused`     |
| `403` | HTTP status | none      | The gateway refuses the request                                                       | `gateway:unmatched-request-is-refused`     |
| `502` | HTTP status | none      | The service does not answer                                                           | `gateway:service-that-is-down-gives-502`   |
| `502` | HTTP status | none      | A redirect leads to an address that is not `https`, or to a host that does not answer | `answers:redirect-is-followed-on-the-host` |
| `503` | HTTP status | none      | The service has no usable credential                                                  | `tokens:service-with-no-token-says-so`     |
