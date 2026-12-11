# Inspect services and their connections in Docker Compose

Open **Dependencies → Service map**. Choose a **Compose file** from the captured
workspace. Each file has its own map, even when two files use the same service
names. You can use this view without Docker, a build or language servers.

1. Open **Overview** to see every declared service and its outgoing links.
   Select a service name or use **Find service** to focus on its neighbours.
   **Open declaration** takes you to the selected service in Browse.
2. Choose **Incoming only** to find services referencing this one, or
   **Outgoing only** to follow its own references. Use **Fit** to see the
   whole neighbourhood. Zoom in and scroll for crowded services.
3. Choose **Startup order** for `depends_on` declarations. Choose **Addresses**
   for literal environment settings such as `PAYMENT_URL=http://payment:8080`
   or `BROKER=kafka:9092` whose host matches another service key in this file.
   **All** combines occurrences for each directed pair.
4. Select an arrow or a link in Overview. Compare the written reference on
   the left with the target service declaration on the right. When several
   entries refer to the same destination, use the dropdown to change the
   occurrence. Select **Pin** to keep one fragment beside the next pair.
   Revisit earlier pairs in **Source evidence** or open a location in Browse.
5. After a saved edit, the map stays on its original capture. **Refresh to
   latest** loads the new capture. Changing file or refreshing clears open
   pairs and the pin. Browse links are available for the current capture only.

## When a connection is missing

Open **Coverage** to check the scope. The map reads direct declarations in one
YAML document. It does not merge overrides, follow includes or `extends`, expand
aliases, substitute variables, load `.env`, or resolve network aliases. A bare
setting such as `PAYMENT_URL` gives no destination. Unmapped entries include
ordinary environment settings unrelated to networking.

A startup prerequisite can exist without a network request. An address may
never be used. Neither establishes a call to a particular handler. To inspect
written code references, return to the [dependency matrix](inspect-dependencies.md).

If the file selector is empty, check the [capture rules and exclusions](../reference/languages.md#shared-limits).
Compose files can contain credentials. Exclude files that should stay outside
Vizzi's source capture. The map accepts up to 1 MiB of UTF-8 text, 512 service
entries and 4,096 matched references per file. A rejected file displays a
diagnostic and leaves other files selectable.
