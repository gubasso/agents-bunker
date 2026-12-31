# Gateway interface contract

The public interface of `SPEC-gateway.md`.

## File formats

### A rule of a service file

- Encoding and syntax: one table of the TOML list `rules`
- Rule: `gateway:unmatched-request-is-refused`

| Field               | Type             | Required | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| ------------------- | ---------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `action`            | string           | yes      | The action that decides the request, or `never` for a request that no setting allows                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `methods`           | list of strings  | yes      | HTTP methods in capitals, or `["*"]`. A small letter is an error of the file, and the message says to write the method in capitals                                                                                                                                                                                                                                                                                                                                                                                             |
| `path`              | string           | yes      | A path pattern. `*` is one segment, `**` is any run of characters, and `{project}` is the project of the request, by [the project in a path](#the-project-in-a-path). `{project}` two times in one pattern is an error of the file. `{project}` and `{id}` can be a part of a segment, such as `{project}-*`. `{id}` is an id of the service that `project.lookup` turns into the name, and it is exactly one segment or a part of one. Where a pattern can take more than one id from a path, the gateway refuses the request |
| `query`             | table of strings | no       | Query pairs that the request must hold                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `body`              | list of strings  | no       | Words, one of which the decoded body or query must hold, also as a part of a longer word. Capitals count as written                                                                                                                                                                                                                                                                                                                                                                                                            |
| `body_unless`       | table            | no       | `{ field, values }`. The rule matches where the top-level `field` of the body or the query holds a value that is not one of `values`, as written after the decoding. An empty `values` matches each value                                                                                                                                                                                                                                                                                                                      |
| `commands`          | list of strings  | no       | Commands, such as `/approve`, one of which must start a line in the decoded body or query                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `graphql.queries`   | boolean          | no       | The rule matches each GraphQL query                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `graphql.mutations` | list of strings  | no       | The rule matches each of these GraphQL mutations                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `project.field`     | string           | no       | The field of the body that holds the project, such as `fields.project.key`                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `project.id_field`  | string           | no       | The field of the body that holds an id of the service                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `project.lookup`    | table            | no       | `{ method, path, body, field }`, the read that turns the id into the name, where `{id}` stands for the id in `path` and `body`. Required with `id_field` and with `{id}` in the path. `method` needs capitals, as in `methods`                                                                                                                                                                                                                                                                                                 |
| `reason`            | string           | yes      | Why the rule exists, for a refusal and for `service list`                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `source`            | string           | no       | The address of the documentation behind the rule                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |

A pattern matches the whole path, from its start to its end, in a rule and in `upstreams`. A pattern that ends in `/**` also matches the path without that end. The gateway decodes a path one time for the match, by `gateway:paths-match-after-decoding`, and capitals count as written. A request takes the action of each rule that matches it, and passes only when each of those actions is allowed.

### The project in a path

This section serves `gateway:unclear-request-is-refused`.

- `{project}` can hold slashes, so one pattern can match a path in several ways, and each way gives a project. The request passes only if each of these projects allows the action of the rule. The reason of a refusal names the project that refuses, and the shortest one where several refuse. With the pattern `/projects/{project}/commits/**`, the path `/projects/acme/foo/commits/x/commits/y` names `acme/foo` and `acme/foo/commits/x`.
- An encoded slash counts as a slash here too. So a client that encodes the slashes in the name of the project gets the same decision.
- The gateway refuses a path of more than 4096 bytes, and a path from which one pattern can take more than 64 projects. A `/` at the end of the path can count as one more project for this limit. An end of `/` or `.git` does not count in the name of a project, by `services:project-names-compare-loosely`. The bytes count in the form that the rules see, by `gateway:paths-match-after-decoding`, and without the query. Each limit has a reason of its own, which names it. The reason of the 64 projects comes before each reason about one project. A storage service has neither limit.
- The user documentation says that a write is refused where the path of a file repeats a word of the address, such as a folder `commits`, and the longer name is not allowed. It says the same for a sign after `{project}` inside a segment, such as the `-` of `{project}-*`, where a later part of the path holds this sign.
- The user documentation also says that a pattern for a write needs a fixed word after `{project}`. With `{project}/**`, the path of `acme/foo` also names `acme`. So each write there is refused where `acme` is not allowed, and the reason names `acme`. Such a pattern also refuses a path with more than 64 segments from the start of the project on, also for a read. The way out is the fixed word. It says that a pattern that ends in `{project}` matches each path below the project too.

### What a rule reads

This section serves `gateway:hidden-body-is-refused`. It holds for each rule with `body`, `body_unless`, `commands`, `graphql`, or a `project` that is in the body, on the requests that its `methods` and its `path` match.

- The gateway reads JSON and `application/x-www-form-urlencoded`, up to 8 MiB, and the query. The limit exists because such a body stays in memory until the decision. The gateway decodes each escape once. Each name and each value counts. The body of a request that passes reaches the service unchanged.
- A body of the type `application/x-www-form-urlencoded` counts only where its first byte is a letter, a digit, `_`, or `%`. Capitals in a content type count as small letters.
- The gateway refuses each other body: a compressed one, a larger one, one with no content type or another one, and one that is not valid for its type or not UTF-8. It also refuses a query with a broken escape or with bytes that are not UTF-8. The answer names the reason, such as the limit, and no part of the body goes to the service. A request with no body passes this test, and so does an empty body, with each content type and with none. A body is empty only where no byte arrives, because a chunked body states no length. Where the content type is missing or empty, or where a body with the type of a form starts with another byte, the reason prints the header to add, ready to copy, such as `-H 'Content-Type: application/json'`.
- Where the user allows `push`, a commit through GraphQL with more than 8 MiB of files is refused too. The user documentation says this, and names `git push` as the way for large files.
- For `body_unless`, a field that stands twice counts twice, a value that is no text matches, and a missing field does not match. A JSON body that is no object matches. In a form and in a query, the gateway reads each name as in the steps 2 and 3 of the section [The field `_method`](#the-field-_method), so `event[]` and `[event]` count as `event`. A query is cut at `;` too.
- So a client cannot send `multipart/*` to such an address.
- On each other address, the gateway reads only the field `_method`, and each other body passes, such as XML with the type of a form. A body with the type of a form, and the body of a `POST` with no content type, have the limit of 8 MiB there too. A body in another form, such as the upload of a plain file, has no limit there.
- A `multipart/*` body has no fixed limit there. It waits on the disk until it is whole, and it goes out only when it does not hold that field. It waits in `$XDG_STATE_HOME/agents-bunker/requests/`, in a file with no name, so that no program finds it and a crash leaves nothing. This place is not in `/tmp` or the runtime folder, because these are often memory. The folder has mode 0700, and the jail never shows it, also where a list opens a folder around it. The space is free as soon as the request is sent, refused, or broken off. A full disk ends only this request, with the status 507. The user documentation says that the content is on the disk for that time.
- A line starts at the start of a value and after each line feed or carriage return. Spaces and tabs before the command do not count, and capitals count as small letters. The command ends where no letter, digit, or underscore follows, so `/merge` does not match `/merged`.
- JSON inside a value of a form or a query stays a text, and its escapes are not decoded. The user documentation states this limit. In a GraphQL request, the gateway refuses `variables` that are a text in place of an object.
- In a GraphQL request, `project.field` and `project.id_field` name a field in the input of a change, such as `issueId`. The gateway reads this field in each change of the request that the rule names, also under an alias, and each one must pass. It takes the value only from `variables`, where the whole input or this field is a variable. Where a value stands in the text of the change, or only in the default value of a variable, the gateway counts the field as not found. The reason then says to send the values as `variables`, for example with `gh api graphql -F issueId=<id>` and `$issueId` in the change.
- The probe and `service explain --body` take the body as JSON. For a client that sends another form, their answer can differ from the decision. The help of the option says this.

### The field `_method`

This section serves `gateway:ambiguous-request-is-refused`. The gateway looks for the field in each body of the type `application/x-www-form-urlencoded`, and in the body of a `POST` with no content type or an empty one. It reads the raw body in this way:

1. It cuts the body at each `&` and each `;`.
2. In each piece, it takes the text before the first `=`. A `+` counts as a space, and each `%XX` is decoded one time. A broken `%` stays as it is and refuses nothing.
3. It takes away the spaces and the signs `[` and `]` at the start, and cuts the rest at the next `[` or `]`.

Where this gives `_method`, the request is refused. Capitals count as written, and no escape of JSON is decoded. For a body with no content type, the reason prints the header to add. In each form of `multipart/*`, a part with the plain name `_method`, in quotes or not, is refused. No other form of the name counts there, and the gateway reads nothing else in the headers of a part.

The user documentation states one limit at the place where a user writes an own service file. Some servers take `_method` from more forms than the gateway reads. So a rule with `POST` for the address of an object also opens a delete there, if the server knows `_method`. The way out is a rule with `POST` for the address of the list only.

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
| `403` | HTTP status | none      | A git server over SSH refuses the key or the repository                               | `services:git-servers-over-ssh-are-served` |
| `502` | HTTP status | none      | The service does not answer, or it answers with the status 101                        | `gateway:service-that-is-down-gives-502`   |
| `502` | HTTP status | none      | A server shows a certificate that the gateway does not trust, or one for another name | `answers:untrusted-server-gets-no-request` |
| `502` | HTTP status | none      | A redirect leads to an address that is not `https`, or to a host that does not answer | `answers:redirect-is-followed-on-the-host` |
| `503` | HTTP status | none      | The service has no usable credential                                                  | `tokens:service-with-no-token-says-so`     |
| `507` | HTTP status | none      | The disk has no room for an upload that waits for its decision                        | `gateway:hidden-body-is-refused`           |
