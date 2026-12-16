# AE-07 — Dynamic Skills & Specialization (`SKILL.md`)

**Status:** Implementado e validado (`cargo check --workspace`, `ae_07_skills`)  
**Data:** 2026-12-16  
**Decisão:** `DEC-07`.

## Entregas
- Novo módulo `crates/auradesk-core/src/application/skill_registry.rs`:
  - `parse_skill_md` para frontmatter YAML (`name`, `description`, `version`, `allowed_tools`, `dependent_tools`, `dependent_skills`) e corpo Markdown.
  - `SkillRegistry::list_metadata` (descoberta leve sem carregar o corpo).
  - `SkillRegistry::resolve` com DFS, detecção obrigatória de ciclos (`skill_cycle`), limite de profundidade (`max_depth`), orçamento de tokens (`max_context_tokens`) e sanitização anti-injection para origens `Workspace`/`User`.
  - `SkillRegistry::load_reference` com carregamento lazy de `references/` e contenção estrita de path/symlink.
  - `SkillRegistry::apply_to_profile` atuando exclusivamente sobre visibilidade (`ToolProfile::skill_requested_tools`), sem elevar privilégios no `Permission Manager`.
- Testes em `crates/auradesk-core/tests/ae_07_skills.rs`.
