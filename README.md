# Umbrella Core

Biblioteca Rust que implementa la lógica de Umbrella Projects. El crate es independiente de Flutter y expone puertos de entrada con DTO de vista para el puente de Desktop.

- `authentication` gestiona el Device Flow, el perfil agnóstico de proveedor y el ciclo de vida de la sesión. El token se guarda en el almacén seguro del sistema.
- `workspace` lista grupos de proyectos mock y consulta el detalle por ID. Ambas consultas exigen una sesión activa.
- `shared_kernel` contiene identificadores y el reloj. `bootstrap.rs` compone los casos de uso con los adaptadores reales o de prueba.

Cada módulo separa dominio, aplicación e infraestructura. Las trazas de los casos de uso de autenticación están disponibles para el consumidor del crate mediante un suscriptor de `tracing`.

```bash
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

La suite cubre las reglas de arquitectura, el ciclo de vida de la sesión, un segundo proveedor simulado y las consultas de proyectos. Las pruebas de GitHub con Wiremock necesitan poder abrir un puerto local y funcionan sin una cuenta de GitHub.
