//! The words the invented names, companies and addresses are made of, and the
//! ones that tell a real name in a sample.
//!
//! Written for this: nobody's data. The commonest names of the region are only
//! in the lists that recognize, since with them well-known people come up.

/// Given names, at most [`GIVEN_ROOM`] characters.
#[rustfmt::skip]
pub(super) const GIVEN: [&str; 120] = [
    "Marta", "Daniela", "Paola", "Lorena", "Irene", "Adela", "Alicia", "Amanda", "Andrea",
    "Antonia", "Blanca", "Camila", "Carolina", "Cecilia", "Clara", "Cristina", "Diana",
    "Elena", "Elisa", "Elvira", "Emilia", "Esperanza", "Estela", "Eugenia", "Fabiola",
    "Fátima", "Felicia", "Gabriela", "Gloria", "Graciela", "Ingrid", "Iris", "Isabel",
    "Jimena", "Josefina", "Julia", "Karina", "Leticia", "Lidia", "Liliana", "Lucía",
    "Luisa", "Magdalena", "Marcela", "Margarita", "Mariana", "Maritza", "Mercedes",
    "Miriam", "Mónica", "Nadia", "Natalia", "Nora", "Norma", "Olga", "Patricia", "Raquel",
    "Rebeca", "Renata", "Rocío", "Sandra", "Silvia", "Sofía", "Susana", "Teresa", "Valeria",
    "Verónica", "Victoria", "Yolanda", "Julio", "Óscar", "Héctor", "Tomás", "Gabriel",
    "Adrián", "Agustín", "Alfonso", "Andrés", "Ángel", "Arturo", "Benjamín", "Camilo",
    "Cristian", "Damián", "Eduardo", "Emilio", "Esteban", "Fabián", "Felipe", "Fernando",
    "Gerardo", "Germán", "Gustavo", "Hugo", "Ignacio", "Ismael", "Iván", "Joaquín", "Joel",
    "Julián", "Leonardo", "Leonel", "Lorenzo", "Lucas", "Marcos", "Mario", "Martín",
    "Mateo", "Matías", "Nelson", "Nicolás", "Noé", "Omar", "Orlando", "Pascual", "Ramiro",
    "Rodolfo", "Rogelio", "Simón", "Vicente",
];

/// Surnames, at most [`SURNAME_ROOM`] characters.
#[rustfmt::skip]
pub(super) const SURNAMES: [&str; 150] = [
    "Solís", "Paz", "Amador", "Funes", "Cárcamo", "Lemus", "Ordóñez", "Valle", "Banegas",
    "Mejía", "Zúniga", "Aguilar", "Alvarado", "Andino", "Aparicio", "Aranda", "Argueta",
    "Avilés", "Ayala", "Baires", "Barahona", "Bautista", "Benítez", "Bonilla", "Bustillo",
    "Cálix", "Campos", "Canales", "Cantarero", "Carranza", "Castillo", "Cerrato", "Chacón",
    "Cisneros", "Claros", "Colindres", "Contreras", "Córdova", "Corrales", "Coto", "Cubas",
    "Dávila", "Discua", "Domínguez", "Duarte", "Durón", "Elvir", "Enamorado", "Erazo",
    "Escalante", "Escoto", "Espinal", "Espinoza", "Estrada", "Fajardo", "Ferrera",
    "Fiallos", "Fonseca", "Fuentes", "Galdámez", "Gálvez", "Garay", "Godoy", "Guerra",
    "Guifarro", "Guillén", "Gutiérrez", "Henríquez", "Inestroza", "Irías", "Laínez",
    "Lanza", "Larios", "Lazo", "Leiva", "Linares", "Loredo", "Lozano", "Macías",
    "Maldonado", "Manzanares", "Maradiaga", "Martel", "Matamoros", "Matute", "Mayorga",
    "Medina", "Melgar", "Membreño", "Mendoza", "Merino", "Milla", "Montes", "Montoya",
    "Nolasco", "Núñez", "Oliva", "Orellana", "Osorio", "Pacheco", "Padilla", "Palma",
    "Paredes", "Pavón", "Pereira", "Pineda", "Ponce", "Posadas", "Quezada", "Quintanilla",
    "Quiroz", "Ramos", "Raudales", "Recinos", "Rivas", "Rodas", "Rosales", "Rubí", "Ruiz",
    "Sabillón", "Salinas", "Sandoval", "Santos", "Sarmiento", "Sauceda", "Sierra", "Sorto",
    "Tábora", "Tejada", "Turcios", "Umaña", "Urbina", "Valdez", "Valladares", "Vallecillo",
    "Vásquez", "Velásquez", "Ventura", "Vijil", "Villalobos", "Villatoro", "Yánez",
    "Zavala", "Zepeda", "Salgado", "Zamora", "Trejo", "Tróchez", "Tinoco", "Suárez",
];

/// How a company starts, at most 13 characters.
#[rustfmt::skip]
pub(super) const OPENINGS: [&str; 30] = [
    "Comercial", "Servicios", "Grupo", "Talleres", "Inversiones", "Distribuidora",
    "Constructora", "Importadora", "Exportadora", "Agencia", "Almacenes", "Bodegas",
    "Farmacia", "Ferretería", "Librería", "Panadería", "Transportes", "Textiles", "Muebles",
    "Repuestos", "Clínica", "Imprenta", "Laboratorio", "Hacienda", "Agropecuaria",
    "Consultores", "Suministros", "Soluciones", "Corporación", "Industrias",
];

/// What follows, at most [`TRADE_ROOM`] characters. None starts with the
/// sound of an `i`, which would make an `e` of the `y` before it.
#[rustfmt::skip]
pub(super) const TRADES: [&str; 200] = [
    "Ceiba", "Roble", "Jade", "Aurora", "Lempa", "Pino", "Cedro", "Caoba", "Laurel",
    "Olivo", "Almendro", "Encino", "Sauce", "Ciprés", "Bambú", "Palmera", "Coral", "Perla",
    "Ámbar", "Ópalo", "Rubí", "Zafiro", "Topacio", "Cuarzo", "Granito", "Mármol", "Bronce",
    "Cobre", "Plata", "Acero", "Níquel", "Cobalto", "Titanio", "Lago", "Río", "Monte",
    "Valle", "Cumbre", "Colina", "Sierra", "Bosque", "Selva", "Pradera", "Llano", "Volcán",
    "Cascada", "Fuente", "Arroyo", "Laguna", "Bahía", "Puerto", "Faro", "Ancla", "Brisa",
    "Viento", "Nube", "Lluvia", "Rocío", "Alba", "Ocaso", "Sol", "Luna", "Estrella",
    "Cometa", "Órbita", "Cosmos", "Planeta", "Eclipse", "Norte", "Oriente", "Poniente",
    "Horizonte", "Cenit", "Colibrí", "Quetzal", "Tucán", "Garza", "Halcón", "Águila",
    "Cóndor", "Gaviota", "Pelícano", "Jilguero", "Gorrión", "Venado", "Jaguar", "Puma",
    "Ocelote", "Tapir", "Delfín", "Tortuga", "Mariposa", "Libélula", "Abeja", "Colmena",
    "Jazmín", "Orquídea", "Girasol", "Clavel", "Azucena", "Magnolia", "Begonia", "Camelia",
    "Dalia", "Violeta", "Lirio", "Tulipán", "Amapola", "Tomillo", "Menta", "Canela",
    "Vainilla", "Cacao", "Café", "Maíz", "Trigo", "Avena", "Cebada", "Arroz", "Mango",
    "Papaya", "Guayaba", "Tamarindo", "Limón", "Naranja", "Toronja", "Ciruela", "Manzana",
    "Durazno", "Cereza", "Uva", "Coco", "Piña", "Melón", "Sandía", "Nogal", "Castaño",
    "Fresno", "Álamo", "Abeto", "Olmo", "Arce", "Acacia", "Guanacaste", "Jacaranda",
    "Flamboyán", "Puente", "Torre", "Arco", "Molino", "Portal", "Plaza", "Castillo",
    "Muralla", "Camino", "Sendero", "Vereda", "Brújula", "Mapa", "Ruta", "Velero", "Timón",
    "Linterna", "Lámpara", "Farol", "Antorcha", "Fogata", "Campana", "Violín", "Guitarra",
    "Marimba", "Tambor", "Flauta", "Arpa", "Compás", "Ritmo", "Melodía", "Armonía",
    "Esfera", "Prisma", "Cubo", "Vértice", "Delta", "Sigma", "Omega", "Alfa", "Gamma",
    "Cima", "Duna", "Oasis", "Arrecife", "Glaciar", "Meseta", "Península", "Turquesa",
    "Esmeralda", "Cristal", "Arcilla", "Manglar", "Barranca",
];

/// Neighborhoods, at most 18 characters.
#[rustfmt::skip]
pub(super) const PLACES: [&str; 80] = [
    "Col. Los Almendros", "Col. Las Camelias", "Col. El Manantial", "Col. Los Jilgueros",
    "Col. La Arboleda", "Col. Los Nogales", "Col. Las Azucenas", "Col. El Trapiche",
    "Col. Los Girasoles", "Col. Las Garzas", "Col. El Algarrobo", "Col. Los Abetos",
    "Col. Las Dalias", "Col. El Mirasol", "Col. Los Fresnos", "Col. La Vertiente",
    "Col. Los Álamos", "Col. Las Begonias", "Col. El Tamarindo", "Col. Los Zorzales",
    "Col. La Floresta", "Col. Los Encinos", "Col. Las Acacias", "Col. El Guayabal",
    "Col. Los Helechos", "Col. Las Magnolias", "Col. El Platanar", "Col. Los Cerezos",
    "Res. Las Brisas", "Res. Los Laureles", "Res. Monte Claro", "Res. Valle Sereno",
    "Res. Lomas Altas", "Res. Villa Jade", "Res. Vista Lago", "Res. Campo Verde",
    "Res. Los Tulipanes", "Res. Las Orquídeas", "Res. Bosque Azul", "Res. La Pradera",
    "Res. Puerta Azul", "Res. Las Veredas", "Res. Los Jazmines", "Res. Villa Serena",
    "Res. Monte Alto", "Res. Las Gardenias", "Res. Río Claro", "Res. Los Olivos",
    "Res. Las Terrazas", "Res. Loma Dorada", "Res. Cielo Abierto", "Res. Las Palmeras",
    "Res. El Horizonte", "Res. La Hondonada", "Bo. El Molino", "Bo. La Fuente",
    "Bo. El Puente", "Bo. Las Flores", "Bo. La Ronda Vieja", "Bo. El Calvario",
    "Bo. La Quebrada", "Bo. El Mercado", "Bo. La Estación", "Bo. El Aserradero",
    "Bo. Las Piedras", "Bo. El Pozo", "Bo. La Cantera", "Bo. El Naranjal",
    "Bo. La Herradura", "Bo. El Recodo", "Bo. Las Pilas", "Bo. El Portón", "Bo. La Cuesta",
    "Bo. El Cafetal", "Bo. La Loma", "Bo. El Zapote", "Bo. Las Cruces", "Bo. El Jícaro",
    "Bo. La Bolsa", "Bo. El Mirador",
];

/// Given names that are only recognized, never given.
#[rustfmt::skip]
pub(super) const KNOWN_GIVEN: [&str; 185] = [
    "Juan", "José", "María", "Ana", "Luis", "Carlos", "Manuel", "Miguel", "Pedro",
    "Francisco", "Antonio", "Roberto", "Ricardo", "Rafael", "Ramón", "Raúl", "Sergio",
    "Víctor", "Wilmer", "Marvin", "Kevin", "Walter", "Xiomara", "Suyapa", "Karla", "Karen",
    "Jessica", "Jennifer", "Laura", "Rosa", "Juana", "Carmen", "Dolores", "Enrique",
    "Ernesto", "Alberto", "Alejandro", "Alejandra", "Alfredo", "Brenda", "Daniel", "David",
    "Denis", "Edgar", "Edwin", "Elmer", "Erick", "Evelyn", "Francisca", "Gerson", "Glenda",
    "Guillermo", "Henry", "Heidy", "Jaime", "Javier", "Jorge", "Jonathan", "Josué",
    "Katherine", "Kenia", "Lesly", "Lourdes", "Luz", "Marco", "Marlon", "Mauricio",
    "Melissa", "Michael", "Mirna", "Nancy", "Nelly", "Osman", "Pablo", "Reina", "René",
    "Reynaldo", "Rigoberto", "Rolando", "Rosario", "Rubén", "Salvador", "Samuel", "Santos",
    "Saúl", "Selvin", "Tania", "Vilma", "Vanessa", "Wendy", "Wilfredo", "Yessenia", "Zoila",
    "Félix", "Claudia", "César", "Beatriz", "Diego", "Regina", "Angélica", "Concepción",
    "Consuelo", "Dora", "Elías", "Elsa", "Ester", "Gladys", "Gilberto", "Humberto", "Jesús",
    "Johana", "Jackeline", "Armando", "Álvaro", "Aurora", "Belinda", "Bessy", "Delmy",
    "Digna", "Domingo", "Elizabeth", "Ena", "Érika", "Fredy", "Geovanny", "Hilda", "Inés",
    "Isaac", "Jacobo", "Lilian", "Lucila", "Maira", "Martha", "Maximiliano", "Melvin",
    "Milton", "Moisés", "Nery", "Nohemí", "Norman", "Octavio", "Pamela", "Pilar",
    "Porfirio", "Ramona", "Reyna", "Ronald", "Rony", "Ruth", "Santiago", "Sara",
    "Sebastián", "Sonia", "Soledad", "Trinidad", "Ulises", "Viviana", "Wilson", "Yadira",
    "Yeni", "John", "James", "Robert", "Mary", "William", "Linda", "Barbara", "Richard",
    "Susan", "Joseph", "Thomas", "Charles", "Christopher", "Lisa", "Matthew", "Anthony",
    "Mark", "Donald", "Steven", "Paul", "Andrew", "George", "Kenneth", "Brian", "Edward",
];

/// Surnames that are only recognized, never given.
#[rustfmt::skip]
pub(super) const KNOWN_SURNAMES: [&str; 102] = [
    "Hernández", "López", "Martínez", "García", "Rodríguez", "González", "Pérez", "Sánchez",
    "Ramírez", "Flores", "Cruz", "Díaz", "Castro", "Zelaya", "Álvarez", "Romero", "Morales",
    "Ortiz", "Molina", "Vargas", "Rivera", "Torres", "Reyes", "Gómez", "Jiménez", "Chávez",
    "Méndez", "Sosa", "Navarro", "Luna", "Lara", "Ochoa", "Herrera", "Castellanos",
    "Nájera", "Guardado", "Izaguirre", "Fernández", "Moreno", "Delgado", "Suazo", "Ávila",
    "Aguirre", "Arias", "Figueroa", "Guevara", "Portillo", "Murillo", "Oseguera", "Madrid",
    "Mercado", "Villeda", "Peña", "Rojas", "Ríos", "Soto", "Vega", "Vallejo", "Cortés",
    "Cabrera", "Calderón", "Cáceres", "Castañeda", "Escobar", "Gallardo", "Guzmán",
    "Ibarra", "Juárez", "León", "Lobo", "Marín", "Márquez", "Miranda", "Mora", "Muñoz",
    "Ortega", "Palacios", "Parada", "Perdomo", "Pinto", "Rosario", "Santamaría", "Serrano",
    "Silva", "Soriano", "Vides", "Smith", "Johnson", "Williams", "Brown", "Jones", "Miller",
    "Davis", "Wilson", "Anderson", "Taylor", "Moore", "Jackson", "Martin", "Lee",
    "Thompson", "White",
];

pub(super) const GIVEN_ROOM: u32 = 10;
pub(super) const SURNAME_ROOM: u32 = 11;
pub(super) const TRADE_ROOM: u32 = 10;
