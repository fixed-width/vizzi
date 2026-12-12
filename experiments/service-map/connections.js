// A service key identifies a Compose role within this demo. Grouping is editorial.
const groups = {
  Storefront: ["frontend-proxy", "frontend", "image-provider", "load-generator"],
  Checkout: ["checkout", "payment", "email", "shipping", "quote"],
  Shopping: ["ad", "cart", "currency", "product-catalog", "recommendation"],
  Orders: ["kafka", "accounting", "fraud-detection", "astronomy-db"],
  Platform: ["valkey-cart", "flagd", "flagd-ui", "otel-collector", "telemetry-docs"],
};

const roles = {
  checkout: ["Checkout", "Go", "cart"],
  payment: ["Payment", "JavaScript", "card"],
  email: ["Email", "Ruby", "mail"],
  shipping: ["Shipping", "Rust", "truck"],
  quote: ["Quote", "PHP", "receipt"],
  kafka: ["Kafka", "orders topic", "stream"],
  accounting: ["Accounting", "C#", "book"],
  "fraud-detection": ["Fraud detection", "Kotlin", "shield"],
  "astronomy-db": ["PostgreSQL", "astronomy-db", "store"],
  "frontend-proxy": ["Frontend proxy", "Envoy"],
  frontend: ["Frontend", "TypeScript"],
  "image-provider": ["Image provider", "nginx"],
  "load-generator": ["Load generator", "Python"],
  ad: ["Ad", "Java"],
  cart: ["Cart", "C#", "cart"],
  currency: ["Currency", "C++"],
  "product-catalog": ["Product catalog", "Go"],
  recommendation: ["Recommendation", "Java"],
  "valkey-cart": ["Valkey", "Cart cache", "store"],
  flagd: ["Flagd", "Go"],
  "flagd-ui": ["Flagd UI", "Elixir"],
  "otel-collector": ["OTel collector", "Telemetry"],
  "telemetry-docs": ["Telemetry docs", "Documentation"],
};

const orderFlow = {
  "checkout/payment": {
    label: "Charge", kind: "gRPC",
    note: "A charge error fails PlaceOrder. The paymentUnreachable flag can redirect the client.",
    left: ["charge", "chargeErr", "redirect", "bindPay", "payAddr"], right: ["payment", "handler", "rpc"],
  },
  "checkout/email": {
    label: "Confirmation", kind: "HTTP",
    note: "Checkout sends an HTTP POST despite the gRPC client setup. On failure it logs a warning and continues.",
    left: ["email", "warn", "unused", "mailAddr"], right: ["route", "schema"],
  },
  "checkout/shipping": {
    label: "/get-quote", kind: "HTTP",
    note: "Checkout requests a shipping estimate. Follow Shipping to Quote to see where the price is calculated.",
    left: ["ship", "shipAddr", "prep"], right: ["shipping", "helper"],
  },
  "shipping/quote": {
    label: "/getquote", kind: "HTTP",
    note: "Shipping posts the item count to /getquote. Quote is absent from Shipping’s startup prerequisites.",
    left: ["quote", "helper", "quoteAddr"], right: ["calculate"],
  },
  "checkout/kafka": {
    label: "Publish", kind: "Kafka",
    note: "Checkout publishes a serialised OrderResult only when a broker is configured. Full supplies the broker address.",
    left: ["send", "guard", "serialise", "message"], right: ["broker", "topic", "overlay"],
  },
  "kafka/accounting": {
    label: "Consume", kind: "Kafka",
    note: "Accounting subscribes to orders and decodes OrderResult. This arrow follows the message from the broker.",
    left: ["broker", "message"], right: ["subscribe", "accountTopic", "decode"],
  },
  "kafka/fraud-detection": {
    label: "Consume", kind: "Kafka",
    note: "Fraud detection has its own subscription to orders. A subscription alone cannot establish delivery.",
    left: ["broker", "message"], right: ["listen", "fraudTopic", "read"],
  },
  "accounting/astronomy-db": {
    label: "Write", kind: "SQL",
    note: "Accounting skips persistence without a connection string. Full configures PostgreSQL for the consumer.",
    left: ["write", "decode", "db"], right: ["connection", "host"],
  },
};

const demoRepo = "https://github.com/open-telemetry/opentelemetry-demo";
const diagramURL = "https://github.com/open-telemetry/opentelemetry.io/blob/" +
  snapshot.diagramRevision + "/content/en/docs/demo/architecture.md";

function inCore(service) {
  return snapshot.services[service][0] === "compose.yaml";
}

function connection(from, to, startup) {
  return {
    from, to, startup, fullOnly: !inCore(from) || !inCore(to),
    id: (startup ? "startup/" : "interaction/") + from + "/" + to,
    name: roles[from][0] + " to " + roles[to][0],
  };
}

function definition(id) {
  const [file, line] = snapshot.services[id];
  return ["Service declaration", file, line, line, ["  " + id + ":"]];
}

const interactions = snapshot.interactions.map(([from, to, protocol, line]) => {
  const path = orderFlow[from + "/" + to];
  const edge = connection(from, to, false);
  if (path) {
    return {
      ...edge, ...path, checked: true,
      left: path.left.map(key => snapshot.fragments[key]),
      right: path.right.map(key => snapshot.fragments[key]),
    };
  }
  return {
    ...edge, kind: protocol, label: protocol, diagram: diagramURL + "#L" + line,
    note: "Published service diagram only. These declarations identify the two roles. Their implementation has not been checked here.",
    left: [definition(from)], right: [definition(to)],
  };
});

const prerequisites = snapshot.startup.map(([from, to, file, line, condition]) => ({
  ...connection(from, to, true),
  label: condition === "service_started" ? "Started" : "Healthy",
  kind: "Startup",
  note: roles[from][0] + " waits for " + roles[to][0] +
    (condition === "service_started" ? " to start." : " to pass its health check.") +
    " This declaration describes startup order only.",
  left: [["Prerequisite", file, line, line + 1, ["      " + to + ":", "        condition: " + condition]]],
  right: [definition(to)],
}));
