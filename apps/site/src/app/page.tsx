import { Nav } from "@/components/Nav";
import { Hero } from "@/components/Hero";
import { ComingFromGoogleTasks, Features, Footer, Install } from "@/components/Sections";

export default function Home() {
  return (
    <>
      <Nav />
      <main>
        <Hero />
        <Features />
        <ComingFromGoogleTasks />
        <Install />
      </main>
      <Footer />
    </>
  );
}
