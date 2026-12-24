import type { Metadata } from "next";
import { Article, Contact, Email } from "@/components/Article";
import { links } from "@/links";

export const metadata: Metadata = {
  title: "Terms of service: Velvet Tasks",
  description: "The terms for Velvet Tasks Sync, our paid sync service.",
};

export default function Terms() {
  return (
    <Article title="Terms of service" dated>
      <p>
        These terms are an agreement between you and Porple LLC for Velvet Tasks Sync. The Velvet Tasks apps and server are open source, and the{" "}
        <a href={links.license}>AGPL-3.0 license</a> covers those. Nothing here takes away a right that license gives you.
      </p>

      <h2>The service</h2>
      <p>
        Velvet Tasks Sync keeps your tasks in step across your devices through a server we run. You don&apos;t need it to use Velvet Tasks, and you can always run your own sync
        server for free.
      </p>

      <h2>Your account and your key</h2>
      <ul>
        <li>You must be at least 16 to have an account.</li>
        <li>Give an email address you can read, and keep your password safe.</li>
        <li>
          <strong>Save your 24-word encryption key.</strong> We don&apos;t have a copy. If you lose it and every signed-in device, nobody can recover your tasks, including us.
        </li>
        <li>Sync isn&apos;t a backup. A task you delete on one device is deleted on the others, so export your tasks now and then.</li>
      </ul>

      <h2>Free trial</h2>
      <p>
        A new subscription starts with a 14-day free trial, one per person. You give a payment card at the start. If you don&apos;t cancel before the trial ends, the first
        payment is taken then. We&apos;ll email you before it ends.
      </p>

      <h2>Price and renewal</h2>
      <ul>
        <li>
          Velvet Tasks Sync costs $2.99 a month or $29.99 a year, plus any tax. The price in your own currency may differ, and checkout shows it before you pay.
        </li>
        <li>It renews each month or year until you cancel.</li>
        <li>You&apos;ll get an email before each renewal, so that you have time to cancel. For a yearly plan, we also email you 30 to 45 days before.</li>
        <li>Link, a Stripe service, sells the subscription and takes the payment. Its terms cover the payment itself.</li>
        <li>If the price goes up, we&apos;ll email you at least 30 days before your next renewal, and you can cancel first.</li>
      </ul>

      <h2>Canceling and refunds</h2>
      <ul>
        <li>
          You can cancel any time in Settings under Account and devices, through Link, or by emailing <Email />. Sync keeps working until the end of the trial or of the time
          you&apos;ve paid for.
        </li>
        <li>
          If you&apos;re not happy, ask within 14 days of your first payment and we&apos;ll refund it in full, for any reason. Later renewals aren&apos;t refundable, which is
          why you get a reminder before each one. The <a href={links.refunds}>refund policy</a> has the details.
        </li>
        <li>That limit doesn&apos;t apply where the law gives you more, or where these terms promise a refund.</li>
      </ul>

      <h2>After your subscription ends</h2>
      <p>Your tasks always stay on your devices. On our server, counted from a few days after the end of your subscription:</p>
      <ul>
        <li>
          <strong>First 30 days:</strong> your devices still receive changes, but new changes aren&apos;t uploaded.
        </li>
        <li>
          <strong>After 30 days:</strong> sync is off.
        </li>
        <li>
          <strong>After 90 days:</strong> we delete the encrypted copy of your tasks. We keep your account, so you can come back.
        </li>
      </ul>
      <p>We email you before sync stops and before anything is deleted.</p>

      <h2>Fair use</h2>
      <p>
        Don&apos;t use the service to break the law, attack or overload it, get into other people&apos;s accounts, resell it, or store things other than your tasks. We can pause
        or close an account that does this. When we can, we&apos;ll tell you first and give you time to export.
      </p>

      <h2>Your tasks are yours</h2>
      <p>You keep all rights to what you write. You only let us store and send the encrypted data so that sync works.</p>

      <h2>If we stop or change the service</h2>
      <p>
        We may improve or change the service. If we ever shut it down, we&apos;ll give at least 60 days&apos; notice and refund the unused part of your subscription.
      </p>

      <h2>What we promise, and what we can&apos;t</h2>
      <p>
        We work to keep the service running and safe, but we can&apos;t promise it will never fail or lose data. Reminders can arrive late or not at all, so don&apos;t rely on
        them alone where missing one could cause harm. As far as the law allows, we provide the service as it is, and our total responsibility to you is limited to what you paid
        in the 12 months before the problem. Nothing here limits rights that consumer law gives you and that can&apos;t be waived.
      </p>

      <h2>Disputes</h2>
      <p>
        Email us first, and we&apos;ll try to put things right. Washington State law applies, and disputes go to the courts there. If you&apos;re a consumer living elsewhere, you
        keep the protections of your local law and can use your local courts where it says so.
      </p>

      <h2>Changes and contact</h2>
      <p>
        If we change these terms in a way that matters, we&apos;ll email you at least 30 days before. If you don&apos;t agree, you can cancel before they start.
      </p>
      <Contact />
    </Article>
  );
}
