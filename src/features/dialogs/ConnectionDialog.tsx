// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { IconCheck, IconFolderOpen } from "@tabler/icons-react";
import { useRef, useState } from "react";
import { Button, Check, cx, Dialog, ErrorNotice, Field, Segments, Spinner } from "@/components/ui";
import { colors, connColor, connect, environments, nextColor, refreshProfiles, report } from "@/lib/actions";
import { engineName } from "@/lib/format";
import {
  type AppError,
  type Dialect,
  type Environment,
  ipc,
  type NewSecrets,
  type Profile,
  type SshAuth,
  type Target,
  type TlsMode,
  toError,
} from "@/lib/ipc";
import { dismiss, set, show } from "@/lib/store";
import { isWindows } from "@/lib/system";
import { defaultPort, emptyTarget, parseUrl } from "@/lib/url";

const hidePassword = (url: string) => url.replace(/^(\s*\w+:\/\/[^:@/]*:)[^@/]+@/, "$1••••••@");
const tlsNote: Record<TlsMode, string> = {
  disable: "Everything, including your password, travels unencrypted.",
  prefer: "Encrypts if the server can. The certificate is not checked.",
  require: "Always encrypts, but does not check who is on the other end.",
  verify: "Always encrypts, and checks the certificate and host name.",
};

export function ConnectionDialog({
  profile,
  engine: first = "postgres",
}: {
  profile: Profile | null;
  engine?: Dialect;
}) {
  const editing = !!profile?.id;
  const [p, setP] = useState<Profile>(
    () =>
      profile ?? {
        id: "",
        name: "",
        engine: first,
        color: nextColor(),
        environment: "development",
        readOnly: false,
        target: emptyTarget(first),
        sample: false,
      },
  );
  const [secrets, setSecrets] = useState<NewSecrets>({});
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState<"test" | "save" | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const [server, setServer] = useState<string | null>(null);
  const t = p.target;
  const change = (x: Partial<Profile>) => {
    setP((o) => ({ ...o, ...x }));
    setServer(null);
  };
  const target = (x: Partial<Target>) => change({ target: { ...t, ...x } });
  const ssh = (x: Partial<Target["ssh"]>) => target({ ssh: { ...t.ssh, ...x } });
  const secret = (x: NewSecrets) => {
    setSecrets((o) => ({ ...o, ...x }));
    setServer(null);
  };
  const file = p.engine === "sqlite";
  const suggested = file
    ? (t.path.split(/[\\/]/).pop() ?? "")
    : [t.database, t.host].filter(Boolean).join(" on ");
  const full = { ...p, name: p.name.trim() || suggested };

  const engine = (e: Dialect) => {
    const port = t.port === defaultPort[p.engine] || !t.port ? defaultPort[e] : t.port;
    change({ engine: e, target: { ...t, port, host: t.host || (e === "sqlite" ? "" : "localhost") } });
  };
  const paste = (text: string) => {
    // A pasted address arrives at once. Its password moves to the password field and is hidden here.
    setUrl(text.length - url.length > 8 ? hidePassword(text) : text);
    const r = parseUrl(text);
    if (!r) return;
    change({ engine: r.engine, target: { ...r.target, ssh: t.ssh } });
    if (r.password && !/^•+$/.test(r.password)) secret({ password: r.password });
  };
  const browse = async (kind: string, key: "path" | "caPath" | "keyPath") => {
    try {
      const path = await ipc.pickOpen(kind);
      if (path) key === "keyPath" ? ssh({ keyPath: path }) : target({ [key]: path });
    } catch (e) {
      report(e);
    }
  };
  const attempt = useRef(0);
  const stop = () => {
    attempt.current++;
    setBusy(null);
  };
  const test = async () => {
    const mine = ++attempt.current;
    setBusy("test");
    setError(null);
    setServer(null);
    try {
      const r = await ipc.testConnection(full, secrets);
      if (mine !== attempt.current) return;
      if (r.type === "ready") setServer(r.server);
      else show({ type: "hostKey", host: r.key, retry: () => void test() });
    } catch (e) {
      if (mine !== attempt.current) return;
      setError(toError(e));
    }
    setBusy(null);
  };
  const save = async (open: boolean) => {
    setBusy("save");
    setError(null);
    try {
      const saved = await ipc.saveConnection(full, secrets);
      // Saving closes the old session, because its settings no longer apply.
      set((s) => ({
        open: s.open.filter((o) => o.id !== saved.id),
        active: s.active === saved.id ? null : s.active,
      }));
      await refreshProfiles();
      dismiss();
      if (open) void connect(saved.id);
    } catch (e) {
      setError(toError(e));
    }
    setBusy(null);
  };
  const keep = editing ? "Leave empty to keep the saved one" : "";
  const secretInput = (id: string, key: keyof NewSecrets) => (
    <input
      id={id}
      type="password"
      autoComplete="off"
      className="field"
      placeholder={keep}
      value={secrets[key] ?? ""}
      onChange={(e) => secret({ [key]: e.target.value === "" && editing ? undefined : e.target.value })}
    />
  );
  const pathInput = (
    id: string,
    value: string,
    onChange: (v: string) => void,
    kind: string,
    key: "path" | "caPath" | "keyPath",
  ) => (
    <div className="flex gap-1.5">
      <input
        id={id}
        className="field font-mono text-12"
        spellCheck={false}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
      <Button onClick={() => void browse(kind, key)}>
        <IconFolderOpen size={15} /> Browse
      </Button>
    </div>
  );

  return (
    <Dialog
      title={editing ? "Edit connection" : "New connection"}
      width={620}
      busy={busy === "save"}
      footer={
        <>
          {busy === "test" ? (
            <Button className="mr-auto" onClick={stop}>
              <Spinner /> Cancel the test
            </Button>
          ) : (
            <Button className="mr-auto" disabled={busy !== null} onClick={() => void test()}>
              Test connection
            </Button>
          )}
          {editing && (
            <Button disabled={busy !== null} onClick={() => void save(false)}>
              Save
            </Button>
          )}
          <Button
            variant="primary"
            disabled={busy !== null || (file && !t.path)}
            onClick={() => void save(true)}
          >
            {busy === "save" && <Spinner />} Save and connect
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        style={connColor(p)}
        onSubmit={(e) => {
          e.preventDefault();
          void save(true);
        }}
      >
        <div className="flex items-end gap-4">
          <Segments
            label="Database type"
            value={p.engine}
            onChange={engine}
            options={(Object.keys(engineName) as Dialect[]).map((v) => ({
              value: v,
              label: v === "mysql" ? "MySQL, MariaDB" : engineName[v],
            }))}
          />
        </div>
        {!editing && !file && (
          <Field label="Paste a connection URL to fill in the form">
            {(id) => (
              <input
                id={id}
                className="field font-mono text-12"
                spellCheck={false}
                placeholder="postgres://user:password@host:5432/database"
                value={url}
                onChange={(e) => paste(e.target.value)}
                onBlur={() => setUrl(hidePassword(url))}
              />
            )}
          </Field>
        )}
        {file ? (
          <Field label="Database file" hint="A new file is created if it does not exist yet.">
            {(id) => pathInput(id, t.path, (path) => target({ path }), "sqlite", "path")}
          </Field>
        ) : (
          <>
            <div className="grid grid-cols-[1fr_96px] gap-3">
              <Field label="Host">
                {(id) => (
                  <input
                    id={id}
                    data-autofocus
                    className="field"
                    spellCheck={false}
                    value={t.host}
                    onChange={(e) => target({ host: e.target.value })}
                  />
                )}
              </Field>
              <Field label="Port">
                {(id) => (
                  <input
                    id={id}
                    className="field"
                    inputMode="numeric"
                    value={t.port || ""}
                    onChange={(e) =>
                      target({ port: Math.min(65535, Number(e.target.value.replace(/\D/g, "")) || 0) })
                    }
                  />
                )}
              </Field>
            </div>
            {p.engine === "mssql" && isWindows && (
              <Check
                label="Use my Windows account"
                checked={t.windowsAuth}
                onChange={(e) => target({ windowsAuth: e.target.checked })}
              />
            )}
            <div className="grid grid-cols-3 gap-3">
              {!t.windowsAuth && (
                <>
                  <Field label="User">
                    {(id) => (
                      <input
                        id={id}
                        className="field"
                        spellCheck={false}
                        autoComplete="off"
                        value={t.user}
                        onChange={(e) => target({ user: e.target.value })}
                      />
                    )}
                  </Field>
                  <Field label="Password">{(id) => secretInput(id, "password")}</Field>
                </>
              )}
              <Field label="Database">
                {(id) => (
                  <input
                    id={id}
                    className="field"
                    spellCheck={false}
                    value={t.database}
                    onChange={(e) => target({ database: e.target.value })}
                  />
                )}
              </Field>
            </div>
            <div className="grid grid-cols-2 gap-3">
              <Field
                label="Encryption"
                hint={<span className={cx(t.tls === "disable" && "text-warn")}>{tlsNote[t.tls]}</span>}
              >
                {(id) => (
                  <select
                    id={id}
                    className="field"
                    value={t.tls}
                    onChange={(e) => target({ tls: e.target.value as TlsMode })}
                  >
                    <option value="disable">Off</option>
                    <option value="prefer">Use TLS if available</option>
                    <option value="require">Require TLS</option>
                    <option value="verify">Require TLS and verify</option>
                  </select>
                )}
              </Field>
              {t.tls === "verify" && (
                <Field label="CA certificate, if not trusted by the system">
                  {(id) => pathInput(id, t.caPath, (caPath) => target({ caPath }), "certificate", "caPath")}
                </Field>
              )}
            </div>
            <div className="flex flex-col gap-3 border-t pt-3">
              <Check
                label="Connect through an SSH tunnel"
                checked={t.ssh.enabled}
                onChange={(e) => ssh({ enabled: e.target.checked })}
              />
              {t.ssh.enabled && (
                <>
                  <div className="grid grid-cols-[1fr_96px_1fr] gap-3">
                    <Field label="SSH host">
                      {(id) => (
                        <input
                          id={id}
                          className="field"
                          spellCheck={false}
                          value={t.ssh.host}
                          onChange={(e) => ssh({ host: e.target.value })}
                        />
                      )}
                    </Field>
                    <Field label="SSH port">
                      {(id) => (
                        <input
                          id={id}
                          className="field"
                          inputMode="numeric"
                          value={t.ssh.port || ""}
                          onChange={(e) =>
                            ssh({ port: Math.min(65535, Number(e.target.value.replace(/\D/g, "")) || 0) })
                          }
                        />
                      )}
                    </Field>
                    <Field label="SSH user">
                      {(id) => (
                        <input
                          id={id}
                          className="field"
                          spellCheck={false}
                          autoComplete="off"
                          value={t.ssh.user}
                          onChange={(e) => ssh({ user: e.target.value })}
                        />
                      )}
                    </Field>
                  </div>
                  <Segments
                    label="SSH sign-in"
                    value={t.ssh.auth}
                    onChange={(auth: SshAuth) => ssh({ auth })}
                    options={[
                      { value: "password", label: "Password" },
                      { value: "key", label: "Key file" },
                      { value: "agent", label: "SSH agent" },
                    ]}
                  />
                  {t.ssh.auth === "password" && (
                    <Field label="SSH password">{(id) => secretInput(id, "sshPassword")}</Field>
                  )}
                  {t.ssh.auth === "key" && (
                    <div className="grid grid-cols-[2fr_1fr] gap-3">
                      <Field label="Private key">
                        {(id) =>
                          pathInput(id, t.ssh.keyPath, (keyPath) => ssh({ keyPath }), "any", "keyPath")
                        }
                      </Field>
                      <Field label="Passphrase">{(id) => secretInput(id, "sshPassphrase")}</Field>
                    </div>
                  )}
                </>
              )}
            </div>
          </>
        )}
        <div className="grid grid-cols-2 gap-x-3 gap-y-4 border-t pt-3">
          <Field label="Name">
            {(id) => (
              <input
                id={id}
                className="field"
                value={p.name}
                placeholder={suggested}
                onChange={(e) => change({ name: e.target.value })}
              />
            )}
          </Field>
          <Field label="Environment">
            {(id) => (
              <select
                id={id}
                className="field"
                value={p.environment}
                onChange={(e) =>
                  change({
                    environment: e.target.value as Environment,
                    ...(e.target.value === "production" && p.color !== "red" && !editing
                      ? { color: "red" }
                      : {}),
                  })
                }
              >
                {Object.entries(environments).map(([v, l]) => (
                  <option key={v} value={v}>
                    {l}
                  </option>
                ))}
              </select>
            )}
          </Field>
          <fieldset>
            <legend className="mb-1 text-12 text-muted">Colour of the spine</legend>
            <div className="flex gap-1">
              {colors.map((c) => (
                <label
                  key={c}
                  className="grid size-7 place-items-center text-[var(--on-conn)] has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-[var(--focus)]"
                  style={{ background: `var(--c-${c})` }}
                  title={c}
                >
                  <input
                    type="radio"
                    name="color"
                    className="sr-only"
                    aria-label={c}
                    checked={p.color === c}
                    onChange={() => change({ color: c })}
                  />
                  {p.color === c && <IconCheck size={16} stroke={3} />}
                </label>
              ))}
            </div>
          </fieldset>
          <div className="self-end pb-1">
            <Check
              label="Read-only"
              hint="Refuses anything that changes data."
              checked={p.readOnly}
              onChange={(e) => change({ readOnly: e.target.checked })}
            />
          </div>
        </div>
        {p.environment === "production" && !p.readOnly && (
          <p className="text-12 text-muted">
            Every statement that changes this database will ask you to type its name first.
          </p>
        )}
        {error && <ErrorNotice error={error} />}
        {server && (
          <p role="status" className="flex items-center gap-2 text-good">
            <IconCheck size={16} /> Connected to {server}
          </p>
        )}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
