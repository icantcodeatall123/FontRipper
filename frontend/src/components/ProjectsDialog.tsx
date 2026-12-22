import { useEffect, useState } from "react";

import { deleteProject, listProjects } from "../api/client";
import type { Base, Listing, Project } from "../api/types";
import { Dialog } from "./Dialog";

interface Props {
  bases: Base[];
  currentId: string | null;
  onOpen: (project: Project) => void;
  onDeleted: (id: string) => void;
  onNew: () => void;
  onClose: () => void;
}

export function ProjectsDialog({ bases, currentId, onOpen, onDeleted, onNew, onClose }: Props) {
  const [projects, setProjects] = useState<Listing<Project> | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    listProjects().then(setProjects, (reason: Error) => setError(reason.message));
  }, []);

  const remove = async (id: string) => {
    try {
      await deleteProject(id);
      setProjects((all) => all && { ...all, items: all.items.filter((project) => project.id !== id) });
      onDeleted(id);
    } catch (reason) {
      setError((reason as Error).message);
    }
  };

  return (
    <Dialog title="Projects" onClose={onClose}>
      {error && <p className="error">{error}</p>}
      {projects?.items.length === 0 && <p>No saved projects yet. Save the current one to see it here.</p>}
      {projects?.problems.map((problem) => (
        <p key={problem} className="warning">
          {problem}
        </p>
      ))}
      <ul className="projects">
        {projects?.items.map((project) => (
          <li key={project.id}>
            <button type="button" className="project" onClick={() => onOpen(project)}>
              <strong>{project.name}</strong>
              <span className="note">
                {bases.find((base) => base.id === project.recipe.base.id)?.family ?? "Missing base font"}, saved{" "}
                {new Date(project.updated_at).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })}
                {project.id === currentId && ", open now"}
              </span>
            </button>
            {confirming === project.id ? (
              <button type="button" className="danger" onClick={() => remove(project.id)}>
                Delete permanently
              </button>
            ) : (
              <button
                type="button"
                className="quiet"
                aria-label={`Delete ${project.name}`}
                onClick={() => setConfirming(project.id)}
              >
                Delete
              </button>
            )}
          </li>
        ))}
      </ul>
      <footer className="dialog-foot">
        <button type="button" onClick={onNew}>
          New project
        </button>
      </footer>
    </Dialog>
  );
}
